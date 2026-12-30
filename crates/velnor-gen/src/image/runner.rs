// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{ImageConfig, ImageHost, MisePlatform, RepoFacts, RunnerLabel};

use crate::ImageError;

pub(super) fn linux_x64(label: &RunnerLabel) -> Result<(), ImageError> {
    match MisePlatform::runner(label.as_str()) {
        Some(platform) if platform.lock_key() != "linux-x64" => Err(ImageError::NotLinuxRunner {
            runner: label.to_string(),
        }),
        None if MisePlatform::names_other_os_or_arch(label.as_str()) => {
            Err(ImageError::NotLinuxRunner {
                runner: label.to_string(),
            })
        }
        _ => Ok(()),
    }
}

fn x64_pool(label: &RunnerLabel) -> Result<(), ImageError> {
    if MisePlatform::is_linux_x64_pool(label.as_str(), None) {
        Ok(())
    } else {
        Err(ImageError::NotLinuxRunner {
            runner: label.to_string(),
        })
    }
}

pub(crate) fn check_runners(facts: &RepoFacts, images: &[ImageConfig]) -> Result<(), ImageError> {
    let runner = &facts.config.runner;
    let mut control: Option<(&str, Option<&RunnerLabel>)> = None;
    for image in images {
        if let Some(label) = &image.control_runner {
            x64_pool(label)?;
        }
        x64_pool(image.publish_runner.as_ref().unwrap_or(runner))?;
        if !facts.config.hosted_runners.contains(runner) && image.publish_runner.is_none() {
            return Err(ImageError::PublishPoolShared {
                image: image.name.clone(),
                runner: runner.to_string(),
            });
        }
        if let Some(pool) = reusable_pull_pool(facts, image) {
            return Err(ImageError::PullPoolReusable {
                image: image.name.clone(),
                runner: pool.to_string(),
            });
        }
        let chosen = image.control_runner.as_ref();
        match control {
            None => control = Some((&image.name, chosen)),
            Some((first, other)) if !same(other, chosen) => {
                return Err(ImageError::ControlRunnerDiffers {
                    first: first.to_owned(),
                    second: image.name.clone(),
                });
            }
            Some(_) => {}
        }
    }
    Ok(())
}

fn reusable_pull_pool<'a>(facts: &'a RepoFacts, image: &'a ImageConfig) -> Option<&'a RunnerLabel> {
    image.hub_pull.as_ref()?;
    let runner = &facts.config.runner;
    let pushes_to_hub = image
        .registries
        .iter()
        .any(|registry| registry.host == ImageHost::DockerHub);
    let publish = (!pushes_to_hub).then(|| image.publish_runner.as_ref().unwrap_or(runner));
    [Some(runner), publish].into_iter().flatten().find(|pool| {
        !is_hosted_pool(facts, pool)
            && !image
                .hub_pull_runners
                .iter()
                .any(|declared| same(Some(declared), Some(pool)))
    })
}

fn is_hosted_pool(facts: &RepoFacts, pool: &RunnerLabel) -> bool {
    let hosted = &facts.config.hosted_runners;
    hosted.contains(pool)
        || (velnor_model::names_known_github_runner(pool.as_str())
            && !hosted.declares_self_hosted(pool.as_str()))
}

fn same(left: Option<&RunnerLabel>, right: Option<&RunnerLabel>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => left.as_str().eq_ignore_ascii_case(right.as_str()),
        _ => false,
    }
}
