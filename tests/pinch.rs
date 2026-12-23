//! Pincement sur le trackpad, face à un petit serveur Wayland qui joue le rôle du bureau.
#![cfg(target_os = "linux")]

use lec360::pinch::Pinch;
use raw_window_handle::{DisplayHandle, RawDisplayHandle, WaylandDisplayHandle};
use std::os::unix::net::UnixStream;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_compositor as client_compositor, wl_registry, wl_surface};
use wayland_client::{Connection, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::wp::pointer_gestures::zv1::server::{
    zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1,
    zwp_pointer_gestures_v1::{self as gestures, ZwpPointerGesturesV1},
};
use wayland_server::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_server::protocol::{wl_compositor, wl_pointer, wl_surface as server_surface};
use wayland_server::{Client, DataInit, Display, DisplayHandle as Handle, New, Resource};

struct Desk {
    trackpad: bool,
    seats: Vec<WlSeat>,
    pinches: Vec<ZwpPointerGesturePinchV1>,
    surface: Option<server_surface::WlSurface>,
}

impl Desk {
    fn announce(&self, seat: &WlSeat) {
        seat.capabilities(match self.trackpad {
            true => Capability::Pointer | Capability::Keyboard,
            false => Capability::Keyboard,
        });
    }
}

type Order = Box<dyn FnOnce(&mut Desk) + Send>;

macro_rules! global {
    ($kind:ty, |$desk:ident, $made:ident| $then:expr) => {
        impl wayland_server::GlobalDispatch<$kind, ()> for Desk {
            fn bind(
                $desk: &mut Self,
                _: &Handle,
                _: &Client,
                new: New<$kind>,
                _: &(),
                init: &mut DataInit<Self>,
            ) {
                let $made = init.init(new, ());
                $then
            }
        }
    };
}

macro_rules! requests {
    ($kind:ty, |$desk:ident, $request:ident, $init:ident| $then:expr) => {
        impl wayland_server::Dispatch<$kind, ()> for Desk {
            fn request(
                $desk: &mut Self,
                _: &Client,
                _: &$kind,
                $request: <$kind as Resource>::Request,
                _: &(),
                _: &Handle,
                $init: &mut DataInit<Self>,
            ) {
                $then
            }
        }
    };
}

global!(WlSeat, |desk, seat| {
    desk.announce(&seat);
    desk.seats.push(seat);
});
global!(ZwpPointerGesturesV1, |_desk, _made| ());
global!(wl_compositor::WlCompositor, |_desk, _made| ());
requests!(WlSeat, |_desk, request, init| {
    if let wl_seat::Request::GetPointer { id } = request {
        init.init(id, ());
    }
});
requests!(ZwpPointerGesturesV1, |desk, request, init| {
    if let gestures::Request::GetPinchGesture { id, .. } = request {
        desk.pinches.push(init.init(id, ()));
    }
});
requests!(wl_compositor::WlCompositor, |desk, request, init| {
    if let wl_compositor::Request::CreateSurface { id } = request {
        desk.surface = Some(init.init(id, ()));
    }
});
requests!(wl_pointer::WlPointer, |_desk, _request, _init| ());
requests!(ZwpPointerGesturePinchV1, |_desk, _request, _init| ());
requests!(server_surface::WlSurface, |_desk, _request, _init| ());

struct Desktop {
    orders: Option<Sender<Order>>,
    thread: Option<JoinHandle<()>>,
}

impl Desktop {
    fn start(socket: UnixStream, knows_gestures: bool) -> Desktop {
        let (orders, received) = channel::<Order>();
        let thread = thread::spawn(move || {
            let mut display = Display::<Desk>::new().unwrap();
            let mut handle = display.handle();
            handle.create_global::<Desk, WlSeat, ()>(5, ());
            handle.create_global::<Desk, wl_compositor::WlCompositor, ()>(4, ());
            if knows_gestures {
                handle.create_global::<Desk, ZwpPointerGesturesV1, ()>(1, ());
            }
            handle.insert_client(socket, Arc::new(())).unwrap();
            let mut desk = Desk {
                trackpad: true,
                seats: Vec::new(),
                pinches: Vec::new(),
                surface: None,
            };
            loop {
                display.dispatch_clients(&mut desk).unwrap();
                match received.recv_timeout(Duration::from_millis(1)) {
                    Ok(order) => order(&mut desk),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => return,
                }
                display.flush_clients().unwrap();
            }
        });
        Desktop {
            orders: Some(orders),
            thread: Some(thread),
        }
    }

    fn order(&self, order: impl FnOnce(&mut Desk) + Send + 'static) {
        self.orders.as_ref().unwrap().send(Box::new(order)).unwrap();
    }

    fn heard(&self, times: usize) {
        for _ in 0..600 {
            let (tx, rx) = channel();
            self.order(move |desk| tx.send(desk.pinches.len()).unwrap());
            if rx.recv().unwrap() == times {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("pincement non écouté");
    }

    fn plug(&self, present: bool) {
        self.order(move |desk| {
            desk.trackpad = present;
            desk.seats.iter().for_each(|s| desk.announce(s));
        });
    }

    /// Un geste entier ; `scales` : écartement des doigts depuis son début.
    fn pinch(&self, scales: &'static [f64]) {
        self.order(move |desk| {
            let surface = desk.surface.as_ref().unwrap();
            let fingers = desk.pinches.last().unwrap();
            fingers.begin(1, 0, surface, 2);
            for scale in scales {
                fingers.update(0, 0.0, 0.0, *scale, 0.0);
            }
            fingers.end(2, 0, 0);
        });
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        self.orders = None;
        let _ = self.thread.take().unwrap().join();
    }
}

struct Window;

impl wayland_client::Dispatch<wl_registry::WlRegistry, GlobalListContents> for Window {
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
delegate_noop!(Window: ignore client_compositor::WlCompositor);
delegate_noop!(Window: ignore wl_surface::WlSurface);

struct Bench {
    pinch: Option<Pinch>,
    woken: Arc<AtomicU32>,
    queue: EventQueue<Window>,
    desktop: Desktop,
}

fn bench(knows_gestures: bool) -> Bench {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let desktop = Desktop::start(theirs, knows_gestures);
    let connection = Connection::from_socket(ours).unwrap();
    let (globals, mut queue) = registry_queue_init::<Window>(&connection).unwrap();
    let handle = queue.handle();
    let compositor: client_compositor::WlCompositor = globals.bind(&handle, 1..=4, ()).unwrap();
    compositor.create_surface(&handle, ());
    queue.roundtrip(&mut Window).unwrap();
    let display = NonNull::new(connection.backend().display_ptr()).unwrap();
    let raw = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(display.cast()));
    let woken = Arc::new(AtomicU32::new(0));
    let count = woken.clone();
    // SAFETY : `queue` garde la connexion ouverte plus longtemps que `pinch`.
    let window = unsafe { DisplayHandle::borrow_raw(raw) };
    let pinch = Pinch::listen(&window, move || {
        count.fetch_add(1, Relaxed);
    });
    Bench {
        pinch,
        woken,
        queue,
        desktop,
    }
}

fn received(pinch: &Pinch, want: f32) -> f32 {
    let (start, mut total) = (Instant::now(), 1.0);
    while (total - want).abs() > 0.001 && start.elapsed() < Duration::from_secs(3) {
        thread::sleep(Duration::from_millis(5));
        total *= pinch.take();
    }
    total
}

#[track_caller]
fn assert_zoom(pinch: &Pinch, want: f32) {
    let got = received(pinch, want);
    assert!((got - want).abs() < 0.001, "{got} au lieu de {want}");
}

#[test]
fn fingers_apart_enlarge_and_together_reduce() {
    let b = bench(true);
    let pinch = b.pinch.as_ref().unwrap();
    assert_eq!(pinch.take(), 1.0);
    b.desktop.heard(1);
    b.desktop.pinch(&[1.25, 1.5, 2.0]);
    assert_zoom(pinch, 2.0);
    assert!(b.woken.load(Relaxed) >= 3, "la fenêtre doit se redessiner");
    // Chaque geste repart de l'écartement qu'ont les doigts en se posant.
    b.desktop.pinch(&[0.75, 0.5]);
    assert_zoom(pinch, 0.5);
}

#[test]
fn a_trackpad_plugged_again_still_works() {
    let b = bench(true);
    b.desktop.heard(1);
    b.desktop.plug(false);
    b.desktop.plug(true);
    b.desktop.heard(2);
    b.desktop.pinch(&[3.0]);
    assert_zoom(b.pinch.as_ref().unwrap(), 3.0);
}

#[test]
fn listening_stops_without_harming_the_window() {
    let mut b = bench(true);
    b.desktop.heard(1);
    let start = Instant::now();
    drop(b.pinch.take().unwrap());
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "fermeture bloquée"
    );
    b.queue.roundtrip(&mut Window).unwrap();
}

#[test]
fn a_desktop_without_gestures_is_fine() {
    let mut b = bench(false);
    assert!(b.pinch.is_none());
    b.queue.roundtrip(&mut Window).unwrap();
}
