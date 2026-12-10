#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(not(windows))]
mod command_line;

fn main() {
    #[cfg(not(windows))]
    command_line::main();

    #[cfg(windows)]
    if let Err(error) = launch() {
        let message = error.to_string().replace('\0', "");
        let encoded: Vec<u16> = message.encode_utf16().chain([0]).collect();
        let title: Vec<u16> = "BG_PR3A · Lỗi".encode_utf16().chain([0]).collect();
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBoxW(owner: isize, text: *const u16, caption: *const u16, flags: u32) -> i32;
        }
        // The two UTF-16 arrays are NUL-terminated and live through the call.
        unsafe {
            MessageBoxW(0, encoded.as_ptr(), title.as_ptr(), 0x10);
        }
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn launch() -> bg_pr3a::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let root = match args.next() {
        None => bg_pr3a::platform::data_root()?,
        Some(option) if option == "--data-dir" => {
            let root = args.next().ok_or("Thiếu thư mục --data-dir")?;
            if args.next().is_some() {
                return Err("Dùng BG_PR3A-cli.exe để chạy lệnh".into());
            }
            root.into()
        }
        Some(_) => return Err("Dùng BG_PR3A-cli.exe để chạy lệnh".into()),
    };
    bg_pr3a::ui::launch(root)
}
