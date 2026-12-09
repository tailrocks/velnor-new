// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

async fn refused(entry: &str, store: &Path) -> String {
    let directories = [("the mise binary directory", store)];
    require_confined(&[entry.to_owned()], &directories)
        .await
        .err()
        .map_or_default(|error| error.to_string())
}

#[tokio::test]
async fn refuses_an_entry_with_a_newline_even_inside_the_store() {
    let store = std::env::temp_dir().join(format!("velnor-paths-{}", std::process::id()));
    std::fs::create_dir_all(&store).expect("create the store");
    let real = std::fs::canonicalize(&store).expect("resolve the store");
    for entry in ["\n", "\r", "/x\nPATH"] {
        let inside = format!("{}/ok{entry}", real.display());
        let message = refused(&inside, &real).await;
        assert!(message.contains("contains a newline"), "{message}");
    }
    let outside = refused("/usr/bin", &real).await;
    assert!(
        outside.contains("outside the read-only tools store"),
        "{outside}"
    );
    let _ = std::fs::remove_dir_all(&store);
}
