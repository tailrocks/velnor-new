// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result, bail};

fn read_jit_file(path: &str) -> Result<String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits().cast_signed())
        .open(path);
    let mut file = match opened {
        Ok(file) => file,
        Err(error) => {
            let is_link = std::fs::symlink_metadata(path)
                .is_ok_and(|metadata| metadata.file_type().is_symlink());
            if is_link {
                bail!("--jit @{path}: the path is a symbolic link; pass the file itself");
            }
            return Err(error).with_context(|| format!("read {path}"));
        }
    };
    let mut text = String::new();
    file.read_to_string(&mut text)
        .with_context(|| format!("read {path}"))?;
    Ok(text)
}

pub(super) fn jit_value(source: &str) -> Result<String> {
    let text = if source == "-" {
        let text = std::io::read_to_string(std::io::stdin())
            .context("read the JIT configuration from standard input")?;
        let null = std::fs::File::open("/dev/null").context("open /dev/null")?;
        rustix::stdio::dup2_stdin(&null).context("close the standard input after the read")?;
        text
    } else if let Some(path) = source.strip_prefix('@') {
        let text = read_jit_file(path)?;
        std::fs::remove_file(path).with_context(|| format!("remove the JIT file {path}"))?;
        text
    } else {
        bail!(
            "--jit takes @FILE or - for standard input; an inline value would show the key in the process list"
        );
    };
    Ok(text.trim().to_owned())
}
