// Compiles the Apache-2.0 emulator control protocol with `protox`, so building
// NEXDROID does not require a system `protoc`.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=proto");
    let fds = protox::compile(
        ["proto/emulator_controller.proto", "proto/snapshot_service.proto"],
        ["proto"],
    )?;
    tonic_prost_build::configure()
        .build_server(false)
        .disable_comments(["."])
        .compile_fds(fds)?;
    Ok(())
}
