// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::image::{IMAGE_SYSROOT_LOCK, IMAGE_WORKFLOW_PATH, ImageBuild};

pub(crate) fn image_paths(build: &ImageBuild<'_>) -> Vec<String> {
    let image = build.image;
    let mut paths = vec![
        IMAGE_WORKFLOW_PATH.to_string(),
        "mise.toml".to_owned(),
        "mise.lock".to_owned(),
        ".velnor/rust-ci.toml".to_owned(),
        ".velnor/rust-ci.lock".to_owned(),
        "**/Cargo.toml".to_owned(),
        "**/Cargo.lock".to_owned(),
        "**/.cargo/**".to_owned(),
        "**/rust-toolchain*".to_owned(),
        ".dockerignore".to_owned(),
        image.dockerfile.clone(),
        format!("{}.dockerignore", image.dockerfile),
        if build.root == "." {
            "**".to_owned()
        } else {
            format!("{}/**", build.root)
        },
    ];
    if image.context != "." {
        paths.push(format!("{}/.dockerignore", image.context));
    }
    for input in &image.inputs {
        paths.extend([input.clone(), format!("{input}/**")]);
    }
    if image.openssl == velnor_model::ImageOpenssl::Sysroot {
        paths.push(IMAGE_SYSROOT_LOCK.to_owned());
    }
    paths
}
