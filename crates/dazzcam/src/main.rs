#![cfg_attr(target_os="windows", windows_subsystem="windows")]

fn main() -> eframe::Result {
    env_logger::init();
    if let Some(result)=dazzcam::desktop_render_cli(){
        if let Err(error)=result{eprintln!("{error}");std::process::exit(1);}return Ok(());
    }
    let result=eframe::run_native(
        "Rust Cam Studio",
        dazzcam::desktop_options(),
        Box::new(|cc| Ok(Box::new(dazzcam::DazzApp::new(cc, Some(dazzcam::desktop_data_directory()))))),
    );
    if let Err(error)=&result {
        rfd::MessageDialog::new().set_title("Rust Cam Studio")
            .set_description(format!("Не удалось открыть окно приложения.\n{error}"))
            .set_level(rfd::MessageLevel::Error).show();
    }
    result
}
