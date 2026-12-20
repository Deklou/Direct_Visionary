fn main() {
    // Skyline hooks are exported by the macro. Bind references inside this NRO
    // locally, while keeping the coordination endpoint discoverable via LookupSymbol.
    if std::env::var_os("CARGO_FEATURE_SHARED_RUNTIME").is_some()
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("switch")
    {
        println!("cargo:rustc-cdylib-link-arg=-Bsymbolic-functions");
    }
}
