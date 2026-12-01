//! Reset the USB connection of the first Maschine controller (Linux).
//! Use it if the lights and display freeze; Padisah also does this itself.
fn main() -> anyhow::Result<()> {
    env_logger_free_log();
    let api = hidapi::HidApi::new()?;
    let d = api
        .device_list()
        .find(|d| d.vendor_id() == padisah_hw::NI_VENDOR_ID)
        .ok_or_else(|| anyhow::anyhow!("no controller found"))?;
    let path = d.path().to_string_lossy().into_owned();
    println!(
        "{}: {}",
        path,
        if padisah_hw::usbreset::reset(&path) {
            "reset"
        } else {
            "reset failed"
        }
    );
    Ok(())
}

fn env_logger_free_log() {}
