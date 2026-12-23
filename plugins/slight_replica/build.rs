use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
}

// Track both detached checkouts (CI) and local commits on the current branch.
// A source archive extracted inside another repository must not claim its revision.
fn revision() -> Option<String> {
    if git(&["rev-parse", "--show-prefix"])? != "plugins/slight_replica/" {
        return None;
    }
    let head = git(&["rev-parse", "--git-path", "HEAD"])?;
    println!("cargo:rerun-if-changed={head}");
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]) {
        let path = git(&["rev-parse", "--git-path", &branch])?;
        println!("cargo:rerun-if-changed={path}");
    }
    git(&["rev-parse", "--verify", "HEAD"])
}

fn main() {
    println!(
        "cargo:rustc-env=VISIONARY_REVISION={}",
        revision().as_deref().unwrap_or("unknown")
    );
    // Skyline hooks are exported by the macro. Bind references inside this NRO
    // locally, while keeping the coordination endpoint discoverable via LookupSymbol.
    if std::env::var_os("CARGO_FEATURE_SHARED_RUNTIME").is_some()
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("switch")
    {
        println!("cargo:rustc-cdylib-link-arg=-Bsymbolic-functions");
    }
}
