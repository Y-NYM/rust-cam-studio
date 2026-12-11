fn main(){
    println!("cargo:rerun-if-changed=../../desktop/windows.rc");
    println!("cargo:rerun-if-changed=../../desktop/RustCam.ico");
    println!("cargo:rerun-if-env-changed=WINDRES");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref()!=Ok("windows")||std::env::var("CARGO_CFG_TARGET_ENV").as_deref()!=Ok("gnu"){return;}
    let Some(tool)=std::env::var_os("WINDRES") else{return;};
    let output=std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("rustcam-resources.o");
    let status=std::process::Command::new(tool).current_dir("../../desktop").arg("windows.rc").arg("-O").arg("coff").arg("-o").arg(&output).status().expect("Windows resource compiler");
    assert!(status.success(),"Windows resource compilation failed");
    println!("cargo:rustc-link-arg-bin=dazzcam={}",output.display());
}
