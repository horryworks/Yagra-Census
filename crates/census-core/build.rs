// SPDX-License-Identifier: AGPL-3.0-only
//! `sqlx::migrate!` watches only the files it has already embedded, so a migration added on its own
//! would be missing from an incremental build. This rebuilds the crate when the folder changes.

fn main() {
    println!("cargo:rerun-if-changed=../../migrations");
}
