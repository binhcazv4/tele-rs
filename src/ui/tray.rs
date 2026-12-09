use eframe::egui::{Context, ViewportCommand};

const ICON: &[u8] = include_bytes!("../../assets/bg_pr3a-window.png");

fn show(ctx: &Context) {
    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(ViewportCommand::Focus);
}

#[cfg(target_os = "linux")]
pub struct Tray {
    _keep_alive: std::sync::mpsc::Sender<()>,
}
#[cfg(target_os = "linux")]
struct Item {
    context: Context,
    icon: ksni::Icon,
}
#[cfg(target_os = "linux")]
impl ksni::Tray for Item {
    fn id(&self) -> String {
        "bg_pr3a".into()
    }
    fn title(&self) -> String {
        "BG_PR3A".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![ksni::Icon {
            width: self.icon.width,
            height: self.icon.height,
            data: self.icon.data.clone(),
        }]
    }
    fn activate(&mut self, _: i32, _: i32) {
        show(&self.context);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: "Mở BG_PR3A".into(),
                activate: Box::new(|item: &mut Self| show(&item.context)),
                ..Default::default()
            }
            .into(),
        ]
    }
}

#[cfg(target_os = "linux")]
impl Tray {
    pub fn start(context: &Context) -> crate::Result<Self> {
        use ksni::blocking::TrayMethods;
        let context = context.clone();
        let rgba = image::load_from_memory(ICON)?.into_rgba8();
        let (w, h) = rgba.dimensions();
        let mut data = rgba.into_raw();
        for rgba in data.chunks_exact_mut(4) {
            rgba.rotate_right(1);
        }
        let (send, recv) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            if let Ok(handle) = (Item {
                context,
                icon: ksni::Icon {
                    width: w as i32,
                    height: h as i32,
                    data,
                },
            })
            .spawn()
            {
                let _ = recv.recv();
                handle.shutdown().wait();
            }
        });
        Ok(Self { _keep_alive: send })
    }
}

#[cfg(windows)]
pub struct Tray {
    _icon: tray_icon::TrayIcon,
}
#[cfg(windows)]
impl Tray {
    pub fn start(context: &Context) -> crate::Result<Self> {
        use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
        let icon = image::load_from_memory(ICON)?.into_rgba8();
        let (w, h) = icon.dimensions();
        let icon = Icon::from_rgba(icon.into_raw(), w, h)?;
        let context = context.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                show(&context);
            }
        }));
        Ok(Self {
            _icon: TrayIconBuilder::new()
                .with_tooltip("BG_PR3A")
                .with_icon(icon)
                .build()?,
        })
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub struct Tray;
#[cfg(not(any(windows, target_os = "linux")))]
impl Tray {
    pub fn start(_: &Context) -> crate::Result<Self> {
        Err("Khay hệ thống không khả dụng".into())
    }
}
