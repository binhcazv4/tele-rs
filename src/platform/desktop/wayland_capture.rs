use crate::Result;
use image::{Rgb, RgbImage};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::{
    io::Read,
    os::fd::AsFd,
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop, event_created_child,
    protocol::{wl_buffer, wl_callback, wl_output, wl_registry, wl_shm, wl_shm_pool},
};
use wayland_protocols::ext::{
    foreign_toplevel_list::v1::client::{
        ext_foreign_toplevel_handle_v1 as handle, ext_foreign_toplevel_list_v1 as list,
    },
    image_capture_source::v1::client::{
        ext_foreign_toplevel_image_capture_source_manager_v1 as source_manager,
        ext_image_capture_source_v1 as source,
    },
    image_copy_capture::v1::client::{
        ext_image_copy_capture_frame_v1 as frame, ext_image_copy_capture_manager_v1 as manager,
        ext_image_copy_capture_session_v1 as session,
    },
};

#[derive(Default)]
struct State {
    shm: Option<wl_shm::WlShm>,
    sources: Option<source_manager::ExtForeignToplevelImageCaptureSourceManagerV1>,
    manager: Option<manager::ExtImageCopyCaptureManagerV1>,
    handles: Vec<(handle::ExtForeignToplevelHandleV1, String)>,
    discovery_done: bool,
    size: Option<(u32, u32)>,
    shm_format: Option<wl_shm::Format>,
    constraints_done: bool,
    stopped: bool,
    transform: Option<WEnum<wl_output::Transform>>,
    result: Option<std::result::Result<(), String>>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name, interface, ..
        } = event
        {
            match interface.as_str() {
                "wl_shm" => state.shm = Some(registry.bind(name, 1, queue, ())),
                "ext_foreign_toplevel_image_capture_source_manager_v1" => {
                    state.sources = Some(registry.bind(name, 1, queue, ()));
                }
                "ext_image_copy_capture_manager_v1" => {
                    state.manager = Some(registry.bind(name, 1, queue, ()))
                }
                "ext_foreign_toplevel_list_v1" => {
                    let _: list::ExtForeignToplevelListV1 = registry.bind(name, 1, queue, ());
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_callback::WlCallback, bool> for State {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        discovery: &bool,
        connection: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if *discovery {
            state.discovery_done = true;
        } else {
            connection.display().sync(queue, true);
        }
    }
}

impl Dispatch<list::ExtForeignToplevelListV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &list::ExtForeignToplevelListV1,
        _: list::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
    event_created_child!(State, list::ExtForeignToplevelListV1, [
        list::EVT_TOPLEVEL_OPCODE => (handle::ExtForeignToplevelHandleV1, ())
    ]);
}

impl Dispatch<handle::ExtForeignToplevelHandleV1, ()> for State {
    fn event(
        state: &mut Self,
        handle: &handle::ExtForeignToplevelHandleV1,
        event: handle::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            handle::Event::Identifier { identifier } => {
                state.handles.push((handle.clone(), identifier))
            }
            handle::Event::Closed => {
                state.handles.retain(|(candidate, _)| candidate != handle);
                handle.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<session::ExtImageCopyCaptureSessionV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &session::ExtImageCopyCaptureSessionV1,
        event: session::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            session::Event::BufferSize { width, height } => state.size = Some((width, height)),
            session::Event::ShmFormat {
                format: WEnum::Value(wl_shm::Format::Xrgb8888),
            } => {
                state.shm_format = Some(wl_shm::Format::Xrgb8888);
            }
            session::Event::ShmFormat {
                format: WEnum::Value(wl_shm::Format::Argb8888),
            } => {
                state.shm_format.get_or_insert(wl_shm::Format::Argb8888);
            }
            session::Event::Done => state.constraints_done = true,
            session::Event::Stopped => state.stopped = true,
            _ => {}
        }
    }
}

impl Dispatch<frame::ExtImageCopyCaptureFrameV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &frame::ExtImageCopyCaptureFrameV1,
        event: frame::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            frame::Event::Transform { transform } => state.transform = Some(transform),
            frame::Event::Ready => state.result = Some(Ok(())),
            frame::Event::Failed { reason } => {
                state.result = Some(Err(format!("Wayland từ chối khung chụp ({reason:?})")))
            }
            _ => {}
        }
    }
}

delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);
delegate_noop!(State: ignore source_manager::ExtForeignToplevelImageCaptureSourceManagerV1);
delegate_noop!(State: ignore source::ExtImageCaptureSourceV1);
delegate_noop!(State: ignore manager::ExtImageCopyCaptureManagerV1);

fn wait(
    queue: &mut EventQueue<State>,
    state: &mut State,
    deadline: Instant,
    finished: impl Fn(&State) -> bool,
) -> Result<()> {
    loop {
        queue.dispatch_pending(state)?;
        if state.stopped {
            return Err("Umbriel đã dừng phiên chụp Wayland".into());
        }
        if finished(state) {
            return Ok(());
        }
        let timeout = deadline.saturating_duration_since(Instant::now());
        if timeout.is_zero() {
            return Err("Hết thời gian chờ Wayland".into());
        }
        queue.flush()?;
        if let Some(read) = queue.prepare_read() {
            let fd = read.connection_fd();
            let mut fds = [PollFd::new(&fd, PollFlags::IN)];
            let timeout = Timespec {
                tv_sec: timeout.as_secs() as i64,
                tv_nsec: timeout.subsec_nanos().into(),
            };
            match poll(&mut fds, Some(&timeout)) {
                Ok(0) => return Err("Hết thời gian chờ khung chụp Wayland".into()),
                Ok(_) => {
                    read.read()?;
                }
                Err(rustix::io::Errno::INTR) => {}
                Err(err) => return Err(err.into()),
            }
        }
    }
}

fn connect(deadline: Instant) -> Result<(EventQueue<State>, State)> {
    let connection = Connection::connect_to_env()?;
    let mut queue = connection.new_event_queue();
    let client = queue.handle();
    connection.display().get_registry(&client, ());
    connection.display().sync(&client, false);
    let mut state = State::default();
    wait(&mut queue, &mut state, deadline, |state| {
        state.discovery_done
    })?;
    Ok((queue, state))
}

pub(super) fn supports_toplevel() -> Result<bool> {
    let (_, state) = connect(Instant::now() + Duration::from_secs(2))?;
    Ok(state.manager.is_some() && state.sources.is_some() && state.shm.is_some())
}

pub(super) fn capture(identifier: &str) -> Result<RgbImage> {
    let deadline = Instant::now() + Duration::from_secs(6);
    let (mut queue, mut state) = connect(deadline)?;
    let client = queue.handle();
    // Umbriel's windows IPC exposes View::extForeignIdentifier() directly.
    let mut matching = state.handles.iter().filter(|(_, id)| id == identifier);
    let (target, _) = matching
        .next()
        .ok_or("Không tìm thấy ID Wayland khớp IPC")?;
    if matching.next().is_some() {
        return Err("ID cửa sổ Wayland không duy nhất".into());
    }
    let target = target.clone();
    let source = state
        .sources
        .as_ref()
        .ok_or("Thiếu giao thức nguồn ảnh Wayland")?
        .create_source(&target, &client, ());
    let session = state
        .manager
        .as_ref()
        .ok_or("Thiếu giao thức chụp ảnh Wayland")?
        .create_session(&source, manager::Options::empty(), &client, ());
    wait(&mut queue, &mut state, deadline, |state| {
        state.constraints_done
    })?;
    let (width, height) = state.size.ok_or("Wayland thiếu kích thước ảnh")?;
    if width < 160 || height < 120 || u64::from(width) * u64::from(height) > 16_777_216 {
        return Err("Kích thước ảnh Wayland ngoài giới hạn".into());
    }
    let format = state
        .shm_format
        .ok_or("Wayland không cấp định dạng SHM RGB tương thích")?;
    let bytes = width * height * 4;
    let mut file = tempfile::tempfile()?;
    file.set_len(u64::from(bytes))?;
    let pool = state.shm.as_ref().ok_or("Thiếu wl_shm")?.create_pool(
        file.as_fd(),
        bytes as i32,
        &client,
        (),
    );
    let buffer = pool.create_buffer(
        0,
        width as i32,
        height as i32,
        (width * 4) as i32,
        format,
        &client,
        (),
    );
    pool.destroy();
    let frame = session.create_frame(&client, ());
    frame.attach_buffer(&buffer);
    frame.damage_buffer(0, 0, width as i32, height as i32);
    frame.capture();
    wait(&mut queue, &mut state, deadline, |state| {
        state.result.is_some()
            || !state
                .handles
                .iter()
                .any(|(candidate, _)| candidate == &target)
    })?;
    if !state
        .handles
        .iter()
        .any(|(candidate, _)| candidate == &target)
    {
        return Err("Cửa sổ Wayland đã đóng trong lúc chụp".into());
    }
    state.result.ok_or("Không có khung chụp Wayland")??;
    if state.transform != Some(WEnum::Value(wl_output::Transform::Normal)) {
        return Err("Biến đổi khung Wayland chưa được hỗ trợ".into());
    }
    let mut pixels = vec![0_u8; bytes as usize];
    file.read_exact(&mut pixels)?;
    let image = RgbImage::from_fn(width, height, |x, y| {
        let offset = ((y * width + x) * 4) as usize;
        let pixel = u32::from_ne_bytes(pixels[offset..offset + 4].try_into().unwrap());
        Rgb([(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8])
    });
    frame.destroy();
    buffer.destroy();
    session.destroy();
    source.destroy();
    queue.flush()?;
    Ok(image)
}
