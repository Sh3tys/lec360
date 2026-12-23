//! Pincement à deux doigts sur le trackpad. La bibliothèque de fenêtres (winit 0.30) ne le transmet
//! pas sous Linux. Le bureau ne l'envoie qu'à la connexion Wayland de la fenêtre : on s'y branche.

use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, JoinHandle};
use wayland_client::backend::Backend;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::protocol::{wl_callback, wl_pointer, wl_registry};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::pointer_gestures::zv1::client::{
    zwp_pointer_gesture_pinch_v1::{Event, ZwpPointerGesturePinchV1},
    zwp_pointer_gestures_v1::ZwpPointerGesturesV1,
};

pub struct Pinch {
    factors: Receiver<f32>,
    connection: Connection,
    queue: QueueHandle<Fingers>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Pinch {
    /// `None` hors de Wayland, ou si le bureau ne connaît pas ce geste. `wake` redessine la fenêtre.
    pub fn listen(
        window: &impl HasDisplayHandle,
        wake: impl Fn() + Send + 'static,
    ) -> Option<Pinch> {
        let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY : la connexion de la fenêtre lui survit, et notre fil est arrêté avant elle.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        let (globals, mut events) = registry_queue_init(&connection).ok()?;
        let queue = events.handle();
        let (moved, factors) = channel();
        let mut fingers = Fingers {
            gestures: globals.bind(&queue, 1..=1, ()).ok()?,
            pinch: None,
            last: 1.0,
            moved,
            wake: Box::new(wake),
        };
        let _: WlSeat = globals.bind(&queue, 1..=5, ()).ok()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = thread::spawn(move || {
            while !stopped.load(Relaxed) && events.blocking_dispatch(&mut fingers).is_ok() {}
        });
        Some(Pinch {
            factors,
            connection,
            queue,
            stop,
            thread: Some(thread),
        })
    }

    /// Agrandissement voulu depuis le dernier appel : 2 si l'écart entre les doigts a doublé.
    pub fn take(&self) -> f32 {
        self.factors.try_iter().product()
    }
}

impl Drop for Pinch {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        // Le fil attend le bureau : on demande une réponse, pour qu'il voie l'ordre d'arrêt.
        self.connection.display().sync(&self.queue, ());
        let _ = self.connection.flush();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Fingers {
    gestures: ZwpPointerGesturesV1,
    pinch: Option<ZwpPointerGesturePinchV1>,
    /// Dernier écart reçu, par rapport au début du geste.
    last: f64,
    moved: Sender<f32>,
    wake: Box<dyn Fn() + Send>,
}

impl Dispatch<WlSeat, ()> for Fingers {
    fn event(
        fingers: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(has),
        } = event
        else {
            return;
        };
        // Un trackpad peut être débranché puis rebranché : l'ancien objet ne reçoit plus rien.
        if !has.contains(Capability::Pointer) {
            fingers.pinch = None;
        } else if fingers.pinch.is_none() {
            let pointer = seat.get_pointer(queue, ());
            fingers.pinch = Some(fingers.gestures.get_pinch_gesture(&pointer, queue, ()));
        }
    }
}

impl Dispatch<ZwpPointerGesturePinchV1, ()> for Fingers {
    fn event(
        fingers: &mut Self,
        _: &ZwpPointerGesturePinchV1,
        event: Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            Event::Begin { .. } => fingers.last = 1.0,
            Event::Update { scale, .. } if scale > 0.0 => {
                let _ = fingers.moved.send((scale / fingers.last) as f32);
                fingers.last = scale;
                (fingers.wake)();
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Fingers {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Fingers: ignore wl_callback::WlCallback);
delegate_noop!(Fingers: ignore wl_pointer::WlPointer);
delegate_noop!(Fingers: ignore ZwpPointerGesturesV1);
