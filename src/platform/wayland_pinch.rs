#[cfg(target_os = "linux")]
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "linux")]
use std::thread;
#[cfg(target_os = "linux")]
use std::time::Duration;

#[cfg(target_os = "linux")]
use wayland_backend::sys::client::Backend;
#[cfg(target_os = "linux")]
use wayland_client::protocol::{wl_pointer, wl_registry, wl_seat};
#[cfg(target_os = "linux")]
use wayland_client::{Connection, Dispatch, QueueHandle};
#[cfg(target_os = "linux")]
use wayland_protocols::wp::pointer_gestures::zv1::client::{
    zwp_pointer_gesture_pinch_v1, zwp_pointer_gestures_v1,
};

/// Handle that cleanly stops and joins the Wayland pinch listener thread before `wl_display` closes.
pub struct PinchListenerHandle {
    #[cfg(target_os = "linux")]
    stop: Arc<AtomicBool>,
    #[cfg(target_os = "linux")]
    join_handle: Option<thread::JoinHandle<()>>,
}

impl PinchListenerHandle {
    pub fn stop(&mut self) {
        #[cfg(target_os = "linux")]
        {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(jh) = self.join_handle.take() {
                let _ = jh.join();
            }
        }
    }
}

#[cfg(target_os = "linux")]
struct PinchState {
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,
    gestures: Option<zwp_pointer_gestures_v1::ZwpPointerGesturesV1>,
    pinch: Option<zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1>,
    last_scale: f64,
    on_pinch: Box<dyn Fn(f32) + Send>,
}

#[cfg(target_os = "linux")]
impl PinchState {
    fn try_bind_pinch(&mut self, qh: &QueueHandle<Self>) {
        if self.pinch.is_some() {
            return;
        }
        if let (Some(pointer), Some(gestures)) = (&self.pointer, &self.gestures) {
            self.pinch = Some(gestures.get_pinch_gesture(pointer, qh, ()));
            log::info!("Bound Wayland zwp_pointer_gesture_pinch_v1 for trackpad pinch-to-zoom");
        }
    }
}

#[cfg(target_os = "linux")]
impl Dispatch<wl_registry::WlRegistry, ()> for PinchState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            if interface == "wl_seat" && state.seat.is_none() {
                let seat = registry.bind::<wl_seat::WlSeat, _, _>(name, version.min(5), qh, ());
                state.seat = Some(seat);
            } else if interface == "zwp_pointer_gestures_v1" && state.gestures.is_none() {
                let g = registry.bind::<zwp_pointer_gestures_v1::ZwpPointerGesturesV1, _, _>(
                    name,
                    version.min(3),
                    qh,
                    (),
                );
                state.gestures = Some(g);
                state.try_bind_pinch(qh);
            }
        }
    }
}

#[cfg(target_os = "linux")]
impl Dispatch<wl_seat::WlSeat, ()> for PinchState {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities { capabilities } = event {
            if let wayland_client::WEnum::Value(caps) = capabilities {
                if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                    state.pointer = Some(seat.get_pointer(qh, ()));
                    state.try_bind_pinch(qh);
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
impl Dispatch<wl_pointer::WlPointer, ()> for PinchState {
    fn event(
        _: &mut Self,
        _: &wl_pointer::WlPointer,
        _: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(target_os = "linux")]
impl Dispatch<zwp_pointer_gestures_v1::ZwpPointerGesturesV1, ()> for PinchState {
    fn event(
        _: &mut Self,
        _: &zwp_pointer_gestures_v1::ZwpPointerGesturesV1,
        _: zwp_pointer_gestures_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(target_os = "linux")]
impl Dispatch<zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1, ()> for PinchState {
    fn event(
        state: &mut Self,
        _: &zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1,
        event: zwp_pointer_gesture_pinch_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_pointer_gesture_pinch_v1::Event::Begin { .. } => {
                state.last_scale = 1.0;
            }
            zwp_pointer_gesture_pinch_v1::Event::Update { scale, .. } => {
                if scale > 0.01 && state.last_scale > 0.01 {
                    let factor = (scale / state.last_scale) as f32;
                    state.last_scale = scale;
                    if (factor - 1.0).abs() > 1e-4 {
                        (state.on_pinch)(factor.clamp(0.5, 2.0));
                    }
                }
            }
            zwp_pointer_gesture_pinch_v1::Event::End { .. } => {
                state.last_scale = 1.0;
            }
            _ => {}
        }
    }
}

/// Spawns a Wayland `zwp_pointer_gestures_v1` pinch listener attached to winit's `wl_display`.
#[cfg(target_os = "linux")]
pub fn spawn_wayland_pinch_listener(
    window: &winit::window::Window,
    on_pinch: impl Fn(f32) + Send + 'static,
) -> Option<PinchListenerHandle> {
    use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};

    let display_handle = window.display_handle().ok()?;
    let RawDisplayHandle::Wayland(wl) = display_handle.as_raw() else {
        return None;
    };

    let display_addr = wl.display.as_ptr() as usize;
    let stop = Arc::new(AtomicBool::new(false));
    let stop_clone = Arc::clone(&stop);

    let join_handle = thread::Builder::new()
        .name("pp-wl-pinch".to_string())
        .spawn(move || {
            let backend = unsafe { Backend::from_foreign_display(display_addr as *mut _) };
            let conn = Connection::from_backend(backend);
            let mut queue = conn.new_event_queue::<PinchState>();
            let qh = queue.handle();

            let display = conn.display();
            let _registry = display.get_registry(&qh, ());

            let mut state = PinchState {
                seat: None,
                pointer: None,
                gestures: None,
                pinch: None,
                last_scale: 1.0,
                on_pinch: Box::new(on_pinch),
            };

            // Initial roundtrips to bind wl_seat, wl_pointer, and zwp_pointer_gestures_v1
            let _ = queue.roundtrip(&mut state);
            let _ = queue.roundtrip(&mut state);

            while !stop_clone.load(Ordering::Relaxed) {
                if queue.dispatch_pending(&mut state).is_err() {
                    break;
                }
                let _ = conn.flush();
                // Sleep briefly; winit's main thread reads from wl_display and populates our queue
                thread::sleep(Duration::from_millis(5));
            }
            // Drop all Wayland proxies explicitly before this thread exits and winit closes wl_display
            drop(state);
            drop(_registry);
            drop(queue);
            drop(conn);
        })
        .ok();

    Some(PinchListenerHandle { stop, join_handle })
}

#[cfg(not(target_os = "linux"))]
pub fn spawn_wayland_pinch_listener(
    _window: &winit::window::Window,
    _on_pinch: impl Fn(f32) + Send + 'static,
) -> Option<PinchListenerHandle> {
    None
}
