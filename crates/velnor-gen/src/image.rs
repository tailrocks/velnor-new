// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod bins;
mod cpu;
mod dockerfile;
mod inputs;
mod runner;

use std::collections::BTreeMap;

use velnor_model::{
    HelperRelease, ImageConfig, ImageHost, ImageOpenssl, MbxStore, MiseBinary, MisePlatform,
    RepoFacts, RepoPath, RepoView, RepositoryIdentity, RustRoot,
};
use velnor_render::{
    IMAGE_WAKE_WORKFLOW_PATH, IMAGE_WORKFLOW_PATH, ImageBuild, ImageMbx, ImageWorkflow,
    render_image_with_mise, trusted_image_steps, trusted_wake_steps,
};

use crate::{GenerateError, Generated, ImageError};
use bins::{packages_of, root_directory, root_of};
use runner::check_runners;

pub(crate) fn image_workflow(
    view: &RepoView,
    facts: &RepoFacts,
    helper: &HelperRelease,
    taken: &BTreeMap<RepoPath, String>,
    mise: Option<&MiseBinary>,
) -> Result<Generated, GenerateError> {
    let images = &facts.config.images;
    if images.is_empty() {
        return Ok(Generated::default());
    }
    if taken.contains_key(&IMAGE_WORKFLOW_PATH) || taken.contains_key(&IMAGE_WAKE_WORKFLOW_PATH) {
        return Err(ImageError::WorkflowTaken.into());
    }
    let RepositoryIdentity::Named(repository) = &view.repository else {
        return Err(ImageError::Unhosted.into());
    };
    if repository.is_empty() {
        return Err(ImageError::Unhosted.into());
    }
    let owner = repository
        .split_once('/')
        .map(|(owner, _)| owner.to_ascii_lowercase());
    check_all(images, &facts.config.default_branch)?;
    check_runners(facts, images)?;
    runner::linux_x64(&facts.config.runner)?;
    let mut builds = Vec::new();
    for image in images {
        check_registries(image, owner.as_deref())?;
        check_tools(facts, image)?;
        check_dockerfile(view, image)?;
        dockerfile::check(view, image)?;
        inputs::check(view, image)?;
        check_stage(view, image)?;
        let root = root_of(facts, image)?;
        let packages = packages_of(image, root)?;
        check_openssl(view, image, root)?;
        check_sysroot(view, image)?;
        check_profile(view, image, root)?;
        cpu::check(view, image, root_directory(root))?;
        builds.push(ImageBuild {
            image,
            root: root_directory(root),
            packages,
            publish_runner: image.publish_runner.as_ref(),
        });
    }
    let workflow = ImageWorkflow {
        images: builds,
        helper,
        repository,
        branch: &facts.config.default_branch,
        required_check: &facts.config.required_check,
        runner: &facts.config.runner,
        control_runner: images
            .first()
            .and_then(|image| image.control_runner.as_ref()),
        self_hosted: facts.config.self_hosted_pools(),
        private: facts.config.private_sources.as_ref(),
        sources: velnor_rust::image_sources_restore(facts),
        mirror: facts
            .config
            .crates_mirror
            .as_ref()
            .filter(|mirror| mirror.runner == facts.config.runner),
        mbx: mbx_of(facts),
        skip_draft_pull_requests: facts.config.skip_draft_pull_requests,
        cancel_superseded_push: facts.config.cancel_superseded_push,
        runners: crate::release::release_runners(helper),
    };
    let files = render_image_with_mise(&workflow, mise).map_err(GenerateError::Rules)?;
    let trusted = trusted_image_steps(&workflow, mise).map_err(GenerateError::Rules)?;
    let mut trusted = BTreeMap::from([(IMAGE_WORKFLOW_PATH, trusted)]);
    if let Some(wake) = trusted_wake_steps(&workflow, mise).map_err(GenerateError::Rules)? {
        trusted.insert(IMAGE_WAKE_WORKFLOW_PATH, wake);
    }
    Ok(Generated {
        files,
        notes: Vec::new(),
        trusted,
    })
}

fn check_all(images: &[ImageConfig], branch: &str) -> Result<(), ImageError> {
    let tag = !branch.is_empty()
        && branch.len() <= 128
        && !branch.starts_with(['.', '-'])
        && branch
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if !tag {
        return Err(ImageError::BranchTag {
            branch: branch.to_owned(),
        });
    }
    let version: Vec<&str> = branch.split('.').collect();
    if branch.starts_with("sha-")
        || version.len() == 3
            && version
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(ImageError::BranchReleaseVersion {
            branch: branch.to_owned(),
        });
    }
    for (index, image) in images.iter().enumerate() {
        for other in &images[index + 1..] {
            for (first, second) in [(image, other), (other, image)] {
                if second.name.starts_with(&format!("{}-v", first.name)) {
                    return Err(ImageError::TagFamilies {
                        first: first.name.clone(),
                        second: second.name.clone(),
                    });
                }
            }
            for registry in &image.registries {
                let reference = registry.reference();
                if other
                    .registries
                    .iter()
                    .any(|candidate| candidate.reference() == reference)
                {
                    return Err(ImageError::RegistryShared {
                        first: image.name.clone(),
                        second: other.name.clone(),
                        reference,
                    });
                }
            }
        }
    }
    Ok(())
}

fn mbx_of(facts: &RepoFacts) -> ImageMbx {
    if !facts.config.mbx.routed() {
        ImageMbx::Off
    } else if facts.config.mbx_store == MbxStore::Shared {
        ImageMbx::Shared
    } else {
        ImageMbx::Private
    }
}

fn check_registries(image: &ImageConfig, owner: Option<&str>) -> Result<(), ImageError> {
    for registry in &image.registries {
        if registry.host == ImageHost::Ghcr
            && owner.is_some_and(|owner| {
                registry
                    .repository
                    .split_once('/')
                    .map(|(namespace, _)| namespace)
                    != Some(owner)
            })
        {
            return Err(ImageError::GhcrNamespace {
                image: image.name.clone(),
                repository: registry.repository.clone(),
            });
        }
    }
    Ok(())
}

fn check_tools(facts: &RepoFacts, image: &ImageConfig) -> Result<(), ImageError> {
    let platform = MisePlatform::runner(facts.config.runner.as_str())
        .unwrap_or_else(|| MisePlatform::new("linux", "x64"));
    for tool in velnor_release::ZIGBUILD_TOOLS {
        match crate::zigbuild::pin(facts, tool, platform) {
            Ok(_) => {}
            Err(velnor_release::ToolKeyRefusal::Repeated) => {
                return Err(ImageError::ToolRepeated {
                    image: image.name.clone(),
                    tool,
                });
            }
            Err(velnor_release::ToolKeyRefusal::NotAccepted) => {
                return Err(ImageError::ToolKeyNotAccepted {
                    image: image.name.clone(),
                    tool,
                    keys: velnor_release::accepted_keys(tool),
                });
            }
            Err(velnor_release::ToolKeyRefusal::Missing) => {
                return Err(ImageError::ToolMissing {
                    image: image.name.clone(),
                    tool,
                });
            }
        }
    }
    Ok(())
}

fn check_dockerfile(view: &RepoView, image: &ImageConfig) -> Result<(), ImageError> {
    let tracked = RepoPath::new(image.dockerfile.as_str())
        .is_ok_and(|path| view.tracked_paths.contains(&path) || view.files.contains_key(&path));
    if !tracked {
        return Err(ImageError::DockerfileMissing {
            image: image.name.clone(),
            path: image.dockerfile.clone(),
        });
    }
    let ignore = if image.context == "." {
        ".dockerignore".to_owned()
    } else {
        format!("{}/.dockerignore", image.context)
    };
    let specific = format!("{}.dockerignore", image.dockerfile);
    let under_gitlink = |path: &str| {
        view.gitlinks
            .iter()
            .any(|link| path == link.as_str() || path.starts_with(&format!("{}/", link.as_str())))
    };
    for path in [image.dockerfile.as_str(), image.context.as_str()] {
        if under_gitlink(path) {
            return Err(ImageError::DockerfileSymlink {
                image: image.name.clone(),
                path: path.to_owned(),
            });
        }
    }
    for path in [image.dockerfile.clone(), ignore, specific] {
        if RepoPath::new(path.as_str()).is_ok_and(|checked| {
            view.symlinks.contains(&checked) || view.gitlinks.contains(&checked)
        }) {
            return Err(ImageError::DockerfileSymlink {
                image: image.name.clone(),
                path,
            });
        }
    }
    Ok(())
}

fn check_stage(view: &RepoView, image: &ImageConfig) -> Result<(), ImageError> {
    let stage = if image.context == "." {
        image.stage.clone()
    } else {
        format!("{}/{}", image.context, image.stage)
    };
    let prefix = format!("{stage}/");
    let ancestors: Vec<&str> = stage
        .match_indices('/')
        .map(|(at, _)| &stage[..at])
        .collect();
    match view
        .tracked_paths
        .iter()
        .chain(view.files.keys())
        .find(|path| {
            path.as_str().starts_with(&prefix)
                || path.as_str() == stage
                || ancestors.contains(&path.as_str())
        }) {
        Some(path) => Err(ImageError::StageTracked {
            image: image.name.clone(),
            path: path.to_string(),
        }),
        None => Ok(()),
    }
}

fn check_profile(view: &RepoView, image: &ImageConfig, root: &RustRoot) -> Result<(), ImageError> {
    if matches!(image.profile.as_str(), "release" | "dev") {
        return Ok(());
    }
    let defined = view
        .files
        .get(&root.manifest)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .and_then(|text| toml::from_str::<toml::Table>(text).ok())
        .and_then(|manifest| {
            manifest
                .get("profile")?
                .as_table()?
                .get(&image.profile)
                .map(toml::Value::is_table)
        })
        .unwrap_or(false);
    if defined {
        Ok(())
    } else {
        Err(ImageError::ProfileUndefined {
            image: image.name.clone(),
            profile: image.profile.clone(),
        })
    }
}

fn check_sysroot(view: &RepoView, image: &ImageConfig) -> Result<(), ImageError> {
    let lock = RepoPath::new(".velnor/image-sysroot.lock").ok();
    let present = lock
        .is_some_and(|path| view.files.contains_key(&path) || view.tracked_paths.contains(&path));
    if image.openssl == ImageOpenssl::Sysroot && !present {
        return Err(ImageError::SysrootLockMissing {
            image: image.name.clone(),
        });
    }
    Ok(())
}

fn check_openssl(view: &RepoView, image: &ImageConfig, root: &RustRoot) -> Result<(), ImageError> {
    if image.openssl != ImageOpenssl::None {
        return Ok(());
    }
    let lock = match root_directory(root) {
        "." => "Cargo.lock".to_owned(),
        directory => format!("{directory}/Cargo.lock"),
    };
    let holds = RepoPath::new(lock)
        .ok()
        .and_then(|path| view.files.get(&path))
        .is_some_and(|bytes| {
            std::str::from_utf8(bytes)
                .ok()
                .and_then(|text| toml::from_str::<toml::Table>(text).ok())
                .and_then(|lock| lock.get("package")?.as_array().cloned())
                .is_some_and(|packages| {
                    packages.iter().any(|package| {
                        package.get("name").and_then(toml::Value::as_str) == Some("openssl-sys")
                    })
                })
        });
    if holds {
        Err(ImageError::OpensslRequired {
            image: image.name.clone(),
        })
    } else {
        Ok(())
    }
}
