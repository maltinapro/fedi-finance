//! The RustFS version of the dev stack (`deploy/dev/compose.yaml`), of the federation test stack
//! (`deploy/federation/compose.yaml`) and of the tests (`testing::RUSTFS_IMAGE`) must be the same (E23-05, E05-12).
//! Renovate updates them in one PR; this test fails if only one place is changed.

use std::path::Path;

use fedifinance_infra::testing::RUSTFS_IMAGE;

const COMPOSE_FILES: [&str; 2] = ["deploy/dev/compose.yaml", "deploy/federation/compose.yaml"];

/// The references of all `image: rustfs/rustfs:<tag>` lines of the compose file.
fn compose_images(file: &str) -> Vec<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(file);
    let compose =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    compose
        .lines()
        .filter_map(|line| line.trim().strip_prefix("image:"))
        .map(|image| image.trim().to_owned())
        .filter(|image| image.starts_with(&format!("{}:", RUSTFS_IMAGE.0)))
        .collect()
}

#[test]
fn rustfs_image_matches_the_dev_and_federation_stacks() {
    let expected = format!("{}:{}", RUSTFS_IMAGE.0, RUSTFS_IMAGE.1);
    for file in COMPOSE_FILES {
        let in_compose = compose_images(file);
        assert!(
            !in_compose.is_empty(),
            "{} is not in {file}",
            RUSTFS_IMAGE.0
        );
        assert!(
            in_compose.iter().all(|image| *image == expected),
            "the test image {expected} differs from {file}: {in_compose:?}"
        );
    }
}
