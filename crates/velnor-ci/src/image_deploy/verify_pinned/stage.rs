// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{binary, valid_inputs};
use crate::cli_image::ImageVerifyPinnedArgs;
use crate::error::CiError;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

pub fn stage(args: &ImageVerifyPinnedArgs, archive: &[u8], size: u64) -> Result<(), CiError> {
    valid_inputs(args)?;
    let bytes = binary(args, archive, size)?;
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&args.out)
        .map_err(|error| CiError::new(format!("cannot create {}: {error}", args.out.display())))?;
    let target = args.out.join(&args.binary);
    let result = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&target)
        .and_then(|mut file| file.write_all(&bytes));
    if let Err(error) = result {
        let _ = fs::remove_file(&target);
        let _ = fs::remove_dir(&args.out);
        return Err(CiError::new(format!(
            "cannot stage {}: {error}",
            target.display()
        )));
    }
    Ok(())
}
