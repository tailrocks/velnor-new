// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::CiError;
use crate::io::{Body, Request, Transport};

const ACCEPT: &str = "application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json";

fn valid_mirror(mirror: &str) -> bool {
    let (host, port) = match mirror.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (mirror, None),
    };
    let host_ok = !host.is_empty()
        && host.len() <= 253
        && !host.starts_with(['.', '-'])
        && !host.ends_with(['.', '-'])
        && !host.contains("..")
        && host.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'-')
        });
    let port_ok = match port {
        Some(port) => {
            !port.is_empty()
                && port.len() <= 5
                && port.bytes().all(|byte| byte.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|number| number != 0)
        }
        None => true,
    };
    host_ok && port_ok
}

fn valid_component(component: &str) -> bool {
    !component.is_empty()
        && component.len() <= 255
        && !component.starts_with(['.', '-'])
        && !component.ends_with(['.', '-'])
        && component.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
        })
}

fn split_image(image: &str) -> Option<(&str, &str)> {
    let (repository, digest) = image.split_once('@')?;
    let hex = digest.strip_prefix("sha256:")?;
    let digest_ok = hex.len() == 64
        && hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    let mut segments = repository.split('/');
    let (Some(namespace), Some(name), None) = (segments.next(), segments.next(), segments.next())
    else {
        return None;
    };
    (digest_ok && valid_component(namespace) && valid_component(name))
        .then_some((repository, digest))
}

pub fn choose_buildkit(
    transport: &dyn Transport,
    mirror: &str,
    image: &str,
) -> Result<String, CiError> {
    if !valid_mirror(mirror) {
        return Err(CiError::new(format!(
            "`{mirror}` is not a mirror registry host like mirror.gcr.io"
        )));
    }
    let (repository, digest) = split_image(image).ok_or_else(|| {
        CiError::new(format!(
            "`{image}` is not a digest-pinned Docker Hub image like moby/buildkit@sha256:<64 hex>"
        ))
    })?;
    let url = format!("https://{mirror}/v2/{repository}/manifests/{digest}");
    let served = transport
        .send(Request {
            method: "GET",
            url,
            headers: vec![("Accept", ACCEPT.to_owned())],
            body: Body::Empty,
        })
        .is_ok_and(|response| {
            response.status == 200 && response.header("docker-content-digest") == Some(digest)
        });
    Ok(if served {
        format!("{mirror}/{image}")
    } else {
        image.to_owned()
    })
}
