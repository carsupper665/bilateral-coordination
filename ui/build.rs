fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var_os("CARGO_FEATURE_TORCH").is_some()
    {
        println!("cargo:rustc-link-lib=delayimp");
        for dll in ["torch.dll", "torch_cpu.dll", "torch_cuda.dll", "c10_cuda.dll"] {
            println!("cargo:rustc-link-arg=/DELAYLOAD:{dll}");
        }
        println!("cargo:rustc-link-arg=/INCLUDE:?warp_size@cuda@at@@YAHXZ");
    }
    tauri_build::build();
}
