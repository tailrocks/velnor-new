// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{ImageConfig, MisePlatform, Os, RepoFacts, RunnerLabel};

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

fn control_pool(label: &RunnerLabel, os: Option<Os>) -> Result<(), ImageError> {
    match MisePlatform::runner(label.as_str()) {
        Some(_) => linux_x64(label),
        None if MisePlatform::is_linux_x64_pool(label.as_str(), os) => Ok(()),
        None => Err(ImageError::NotLinuxRunner {
            runner: label.to_string(),
        }),
    }
}

fn publish_runner(label: &RunnerLabel) -> Result<(), ImageError> {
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
            control_pool(label, facts.config.os)?;
        }
        if let Some(label) = &image.publish_runner {
            linux_x64(label)?;
        }
        publish_runner(image.publish_runner.as_ref().unwrap_or(runner))?;
        if !facts.config.hosted_runners.contains(runner) && image.publish_runner.is_none() {
            return Err(ImageError::PublishPoolShared {
                image: image.name.clone(),
                runner: runner.to_string(),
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

fn same(left: Option<&RunnerLabel>, right: Option<&RunnerLabel>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => left.as_str().eq_ignore_ascii_case(right.as_str()),
        _ => false,
    }
}
