fn main() {
    println!("cargo:rerun-if-env-changed=BG_PR3A_BUILD_COMMIT");
    let commit = std::env::var("BG_PR3A_BUILD_COMMIT")
        .ok()
        .or_else(|| {
            let out = std::process::Command::new("git")
                .args(["rev-parse", "--short=12", "HEAD"])
                .output()
                .ok()?;
            out.status
                .success()
                .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        })
        .unwrap_or_else(|| "unknown".into());
    println!("cargo:rustc-env=BG_PR3A_BUILD_COMMIT={commit}");
}
