//! Reverse-engineering helper for adding new devices.
//!
//! Lists every Native Instruments device, prints its HID report descriptor
//! and then dumps every input report while you press pads and buttons.
//!
//!     cargo run -p padisah-hw --example hid-dump            # first NI device
//!     cargo run -p padisah-hw --example hid-dump -- 1600    # by product id (hex)
//!
//! Please attach the output to a "device support" issue on GitHub.

use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let api = hidapi::HidApi::new()?;
    let want = std::env::args()
        .nth(1)
        .and_then(|s| u16::from_str_radix(&s, 16).ok());
    let mut chosen = None;
    println!("Native Instruments HID devices:");
    for d in api
        .device_list()
        .filter(|d| d.vendor_id() == padisah_hw::NI_VENDOR_ID)
    {
        println!(
            "  {:04x}:{:04x}  {:<32} interface {}  usage page {:04x}",
            d.vendor_id(),
            d.product_id(),
            d.product_string().unwrap_or("?"),
            d.interface_number(),
            d.usage_page()
        );
        if chosen.is_none() && want.is_none_or(|w| w == d.product_id()) {
            chosen = Some(d.clone());
        }
    }
    let Some(info) = chosen else {
        println!("No matching device. Is it plugged in, and do you have permission (udev rules)?");
        return Ok(());
    };
    let dev = info.open_device(&api)?;
    let mut desc = [0u8; 4096];
    match dev.get_report_descriptor(&mut desc) {
        Ok(n) => {
            println!("\nReport descriptor ({n} bytes):");
            for chunk in desc[..n].chunks(16) {
                println!(
                    "  {}",
                    chunk
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
        }
        Err(e) => println!("\n(report descriptor unavailable: {e})"),
    }
    println!("\nDumping input reports — press pads and buttons, Ctrl+C to quit.\n");
    let start = Instant::now();
    let mut buf = [0u8; 1024];
    let mut last: Vec<u8> = Vec::new();
    loop {
        let n = dev.read_timeout(&mut buf, 1000)?;
        if n == 0 || buf[..n] == last[..] {
            continue;
        }
        last = buf[..n].to_vec();
        println!(
            "{:9.3}s  [{:3}]  {}",
            start.elapsed().as_secs_f32(),
            n,
            buf[..n]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
}
