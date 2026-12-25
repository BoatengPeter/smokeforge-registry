//! Stops a release build that would ship without the address of its API.

#[path = "src/api_config.rs"]
mod api_config;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/api_config.rs");
    println!("cargo::rerun-if-env-changed=SMOKEFORGE_API_MODE");
    println!("cargo::rerun-if-env-changed=SMOKEFORGE_API_URL");

    let mode = std::env::var("SMOKEFORGE_API_MODE").ok();
    let url = std::env::var("SMOKEFORGE_API_URL").ok();
    let release = std::env::var("PROFILE").is_ok_and(|profile| profile == "release");

    if let Err(error) = api_config::resolve(mode.as_deref(), url.as_deref(), release) {
        println!("cargo::error={error}");
    }
}
