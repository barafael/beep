//! `cargo testbox vnc`: the box's displays in one window, each from the VNC socket its
//! `with-display` serves, side by side as their toggles pick (with a window each, only the
//! window manager could put two side by side). Once connected, the viewer
//! restricts itself with Landlock (`testbox_vnc::sandbox`).

// Every outcome is handled: a discarded `Result` would hide a failure.
#![deny(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use slint::{
    ComponentHandle, FilterModel, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel, Weak,
};
use testbox_tools::Report;
use testbox_vnc::{ConnectError, Frame, NamedKey, VncClient, X11Event};
use tokio::sync::mpsc;

// Edition 1.19's changes (repeaters sizing their parent, height-for-width cells of a fixed width,
// binding loops) don't reach this window: its repeaters are all in layouts, no text wraps.
slint::slint! {
    #[edition = "1.19"]
    import { CheckBox, Palette } from "std-widgets.slint";

    // Where a display is: connecting, showing itself, or ended (or never connected).
    export enum Status { connecting, live, ended }

    export struct Screen {
        // Its place among all the displays, which the callbacks name it by.
        index: int,
        name: string,
        frame: image,
        status: Status,
        // Why it ended.
        reason: string,
        shown: bool,
    }

    // The viewer's input to the display numbered `index`.
    export global Input {
        in property <bool> interactive;
        // The pointer at (x, y) of the frame's pixels, with these buttons down.
        callback pointer(index: int, x: float, y: float, left: bool, middle: bool, right: bool);
        // A wheel step.
        callback wheel(index: int, x: float, y: float, up: bool);
        // A key, by the text Slint gives it, pressed or released.
        callback key(index: int, text: string, down: bool);
    }

    component Pane inherits VerticalLayout {
        in property <Screen> screen;
        spacing: 2px;

        Text {
            text: root.screen.status == Status.live ? root.screen.name
                : root.screen.status == Status.connecting ? root.screen.name + ": connecting"
                : root.screen.name + ": " + root.screen.reason;
            color: Palette.foreground;
        }
        Rectangle {
            // As `image-fit: contain` draws the frame: scaled to fit, centred.
            property <float> scale: min(
                self.width / max(1px, root.screen.frame.width * 1px),
                self.height / max(1px, root.screen.frame.height * 1px));
            property <length> left-edge: (self.width - root.screen.frame.width * 1px * scale) / 2;
            property <length> top-edge: (self.height - root.screen.frame.height * 1px * scale) / 2;
            property <bool> left-down;
            property <bool> middle-down;
            property <bool> right-down;
            Image {
                source: root.screen.frame;
                image-fit: contain;
                width: 100%;
                height: 100%;
            }
            keys := FocusScope {
                enabled: Input.interactive;
                key-pressed(event) => {
                    Input.key(root.screen.index, event.text, true);
                    accept
                }
                key-released(event) => {
                    Input.key(root.screen.index, event.text, false);
                    accept
                }
                TouchArea {
                    enabled: Input.interactive;
                    function frame-x() -> float { (self.mouse-x - left-edge) / (1px * scale) }
                    function frame-y() -> float { (self.mouse-y - top-edge) / (1px * scale) }
                    function report() {
                        Input.pointer(root.screen.index, frame-x(), frame-y(), left-down, middle-down,
                            right-down);
                    }
                    pointer-event(event) => {
                        if event.kind == PointerEventKind.down {
                            keys.focus();
                        }
                        if event.kind == PointerEventKind.down || event.kind == PointerEventKind.up {
                            if event.button == PointerEventButton.left {
                                left-down = event.kind == PointerEventKind.down;
                            }
                            if event.button == PointerEventButton.middle {
                                middle-down = event.kind == PointerEventKind.down;
                            }
                            if event.button == PointerEventButton.right {
                                right-down = event.kind == PointerEventKind.down;
                            }
                        }
                        report();
                    }
                    moved => {
                        report();
                    }
                    scroll-event(event) => {
                        Input.wheel(root.screen.index, frame-x(), frame-y(), event.delta-y > 0);
                        accept
                    }
                }
            }
        }
    }

    export component Viewer inherits Window {
        title: "testbox";
        preferred-width: 1600px;
        preferred-height: 1000px;
        // The widgets' own colours follow the scheme; a light one's labels are unreadable on
        // the displays' black.
        background: Palette.background;
        default-font-size: 16px;
        init => {
            Palette.color-scheme = ColorScheme.dark;
        }
        // All the displays, for the toggles, and the ones they show.
        in property <[Screen]> screens;
        // The shown ones: portrait beside landscape, which stack.
        in property <[Screen]> tall-panes;
        in property <[Screen]> wide-panes;
        callback toggled(index: int, shown: bool);

        VerticalLayout {
            padding: 4px;
            spacing: 4px;
            HorizontalLayout {
                spacing: 12px;
                alignment: start;
                for screen in root.screens: CheckBox {
                    text: screen.name;
                    checked: screen.shown;
                    toggled => {
                        root.toggled(screen.index, self.checked);
                    }
                }
                Text {
                    text: Input.interactive ? "input on" : "watching: input off";
                    color: Palette.foreground;
                    vertical-alignment: center;
                }
            }
            HorizontalLayout {
                spacing: 4px;
                for screen in root.tall-panes: Pane {
                    screen: screen;
                }
                if root.wide-panes.length > 0: VerticalLayout {
                    spacing: 4px;
                    for screen in root.wide-panes: Pane {
                        screen: screen;
                    }
                }
            }
        }
    }
}

fn main() -> std::process::ExitCode {
    // No D-Bus: an address zbus rejects, so Slint's watcher of the desktop's settings (light or
    // dark), which no Cargo feature turns off, gives up quietly
    // (i-slint-backend-winit xdg_desktop_settings.rs `portal_unavailable`) instead of failing
    // on the sandbox.
    // SAFETY: the process's only thread yet; nothing reads the environment concurrently.
    unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "disabled:") };
    testbox_tools::exit("testbox-viewer", run())
}

/// What the viewer itself fails at; testbox-vnc's failures come as its own.
#[derive(Debug, thiserror::Error)]
enum ViewerError {
    #[error("starting a tokio runtime")]
    Runtime {
        #[source]
        source: std::io::Error,
    },
    /// Its connection to the desktop's display, mostly.
    #[error("making the window")]
    NewWindow {
        #[source]
        source: slint::PlatformError,
    },
    #[error("showing the window")]
    ShowWindow {
        #[source]
        source: slint::PlatformError,
    },
    #[error("running the window's event loop")]
    RunWindow {
        #[source]
        source: slint::PlatformError,
    },
}

/// What a display's task and the window share: whether its toggle shows it, and whether a frame
/// of it is on its way to the window.
struct Shared {
    shown: AtomicBool,
    in_flight: AtomicBool,
}

/// The box's displays in one window (`cargo testbox vnc`).
#[derive(clap::Parser)]
#[command(name = "testbox-viewer")]
struct Cli {
    #[command(flatten)]
    displays: testbox_vnc::Displays,
}

/// The viewer, to its window's end; any failure, to be reported, whoever's type it is.
fn run() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let Cli {
        displays: testbox_vnc::Displays {
            interactive,
            targets,
        },
    } = clap::Parser::parse();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|source| ViewerError::Runtime { source })?;
    // Every socket opens before the sandbox closes: a display that isn't there shows why.
    let clients: Vec<Result<VncClient, ConnectError>> = targets
        .iter()
        .map(|target| runtime.block_on(testbox_vnc::connect(&target.socket)))
        .collect();
    // The window's connection to the desktop's display opens here.
    let viewer = Viewer::new().map_err(|source| ViewerError::NewWindow { source })?;
    let screens = Rc::new(VecModel::from(
        targets
            .iter()
            .zip(&clients)
            .enumerate()
            .map(|(index, (target, client))| Screen {
                index: i32::try_from(index).unwrap_or(i32::MAX),
                name: target.name.clone().into(),
                frame: slint::Image::default(),
                status: match client {
                    Ok(_) => Status::Connecting,
                    Err(_) => Status::Ended,
                },
                reason: match client {
                    Ok(_) => Default::default(),
                    Err(error) => Report(error).to_string().into(),
                },
                shown: true,
            })
            .collect::<Vec<_>>(),
    ));
    // Panes for the shown ones only: a hidden element would keep its place in the layout. A
    // display is landscape until its first frame says otherwise.
    let panes = |tall: bool| {
        ModelRc::new(FilterModel::new(screens.clone(), move |screen: &Screen| {
            let size = screen.frame.size();
            screen.shown && (size.height > size.width) == tall
        }))
    };
    viewer.set_screens(ModelRc::from(screens.clone()));
    viewer.set_tall_panes(panes(true));
    viewer.set_wide_panes(panes(false));
    let input = viewer.global::<Input>();
    input.set_interactive(interactive);
    viewer
        .show()
        .map_err(|source| ViewerError::ShowWindow { source })?;
    let restricted = testbox_vnc::sandbox(readable())?;
    eprintln!(
        "testbox-viewer: Landlock {:?}, no_new_privs {}",
        restricted.ruleset, restricted.no_new_privs
    );

    let mut inputs = Vec::new();
    let mut shared = Vec::new();
    let mut followed = Vec::new();
    for (index, client) in clients.into_iter().enumerate() {
        let (input, events) = mpsc::unbounded_channel();
        let display = Arc::new(Shared {
            shown: AtomicBool::new(true),
            in_flight: AtomicBool::new(false),
        });
        inputs.push(input);
        shared.push(display.clone());
        if let Ok(client) = client {
            followed.push(runtime.spawn(follow(index, client, viewer.as_weak(), events, display)));
        }
    }
    viewer.on_toggled(move |index, shown| {
        let Ok(position) = usize::try_from(index) else {
            return;
        };
        if let Some(mut screen) = screens.row_data(position) {
            screen.shown = shown;
            screens.set_row_data(position, screen);
        }
        if let Some(display) = shared.get(position) {
            display.shown.store(shown, Ordering::Relaxed);
        }
    });
    let pointers = inputs.clone();
    input.on_pointer(move |index, x, y, left, middle, right| {
        let buttons = u8::from(left) | u8::from(middle) << 1 | u8::from(right) << 2;
        send(&pointers, index, testbox_vnc::pointer(x, y, buttons));
    });
    let wheels = inputs.clone();
    input.on_wheel(move |index, x, y, up| {
        for event in testbox_vnc::wheel(x, y, up) {
            send(&wheels, index, event);
        }
    });
    input.on_key(move |index, text: slint::SharedString, down| {
        if let Some(keysym) = keysym(&text) {
            send(&inputs, index, testbox_vnc::key(keysym, down));
        }
    });
    // The displays' tasks run on the runtime's thread until the window closes.
    viewer
        .run()
        .map_err(|source| ViewerError::RunWindow { source })?;
    // Its callbacks hold the input senders: dropped, each task sees its input end, and closes
    // its connection.
    drop(viewer);
    runtime.block_on(async {
        for display in followed {
            if let Err(error) = display.await {
                eprintln!("testbox-viewer: a display's task ended: {error}");
            }
        }
    });
    Ok(())
}

/// Where the window still reads once sandboxed: libraries, fonts, cursor themes.
fn readable() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    ["/usr", "/etc", "/proc", "/sys", "/dev"]
        .into_iter()
        .map(PathBuf::from)
        .chain(home.into_iter().flat_map(|home| {
            [
                ".cache/fontconfig",
                ".config/fontconfig",
                ".local/share/fonts",
                ".icons",
                ".local/share/icons",
            ]
            .map(|place| home.join(place))
        }))
        .filter(|place| place.exists())
        .collect()
}

/// Display `index` into the window until it closes: a frame only while its toggle shows it, and
/// one at a time (a slow window takes fewer, never a queue of them); a change left untaken shows
/// with the next tick.
async fn follow(
    index: usize,
    client: VncClient,
    viewer: Weak<Viewer>,
    input: mpsc::UnboundedReceiver<X11Event>,
    display: Arc<Shared>,
) {
    let frame = Mutex::new(Frame::default());
    let ended = testbox_vnc::follow(client, &frame, input, |frame| {
        let ready =
            display.shown.load(Ordering::Relaxed) && !display.in_flight.load(Ordering::Acquire);
        if ready && frame.take_changed().is_some() {
            display.in_flight.store(true, Ordering::Release);
            // The whole frame: Slint's image takes a buffer of its own.
            let pixels = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                frame.rgba(),
                frame.width().into(),
                frame.height().into(),
            );
            let landed = display.clone();
            shown(&viewer, index, Shown::Frame(pixels), move || {
                landed.in_flight.store(false, Ordering::Release);
            });
        }
    })
    .await;
    shown(
        &viewer,
        index,
        Shown::Ended(Report(&ended).to_string()),
        || {},
    );
}

/// What a display's task puts into the window.
enum Shown {
    /// A frame: the display is live.
    Frame(SharedPixelBuffer<Rgba8Pixel>),
    /// Why it ended; its last frame stays.
    Ended(String),
}

/// Puts what display `index` shows into the window, then `landed`.
fn shown(
    viewer: &Weak<Viewer>,
    index: usize,
    shown: Shown,
    landed: impl FnOnce() + Send + 'static,
) {
    let updated = viewer.upgrade_in_event_loop(move |viewer| {
        let screens = viewer.get_screens();
        if let Some(mut screen) = screens.row_data(index) {
            match shown {
                Shown::Frame(pixels) => {
                    screen.frame = slint::Image::from_rgba8(pixels);
                    screen.status = Status::Live;
                }
                Shown::Ended(reason) => {
                    screen.status = Status::Ended;
                    screen.reason = reason.into();
                }
            }
            screens.set_row_data(index, screen);
        }
        landed();
    });
    if let Err(error) = updated {
        eprintln!("testbox-viewer: the window is gone: {error}");
    }
}

fn send(inputs: &[mpsc::UnboundedSender<X11Event>], index: i32, event: X11Event) {
    let input = usize::try_from(index)
        .ok()
        .and_then(|index| inputs.get(index));
    if let Some(input) = input
        && let Err(mpsc::error::SendError(event)) = input.send(event)
    {
        eprintln!("testbox-viewer: display {index} closed, {event:?} not sent");
    }
}

/// The X keysym for a key as Slint gives it: a character, or one of Slint's private-use codes
/// for the other keys (internal/common/key_codes.rs).
fn keysym(text: &str) -> Option<u32> {
    use slint::platform::Key;
    let mut characters = text.chars();
    let (Some(character), None) = (characters.next(), characters.next()) else {
        return None;
    };
    let named = [
        (Key::Backspace, NamedKey::Backspace),
        (Key::Tab, NamedKey::Tab),
        (Key::Return, NamedKey::Return),
        (Key::Escape, NamedKey::Escape),
        (Key::Delete, NamedKey::Delete),
        (Key::Shift, NamedKey::ShiftLeft),
        (Key::ShiftR, NamedKey::ShiftRight),
        (Key::Control, NamedKey::ControlLeft),
        (Key::ControlR, NamedKey::ControlRight),
        (Key::Alt, NamedKey::Alt),
        (Key::AltGr, NamedKey::AltGr),
        (Key::Meta, NamedKey::Meta),
        (Key::LeftArrow, NamedKey::Left),
        (Key::UpArrow, NamedKey::Up),
        (Key::RightArrow, NamedKey::Right),
        (Key::DownArrow, NamedKey::Down),
        (Key::Home, NamedKey::Home),
        (Key::End, NamedKey::End),
        (Key::PageUp, NamedKey::PageUp),
        (Key::PageDown, NamedKey::PageDown),
        (Key::Insert, NamedKey::Insert),
    ];
    if let Some((_, named)) = named.iter().find(|(key, _)| char::from(*key) == character) {
        return Some(named.keysym());
    }
    // Slint's other named keys: none of them is sent.
    if character.is_control() || ('\u{f700}'..='\u{f8ff}').contains(&character) {
        return None;
    }
    Some(testbox_vnc::character_keysym(character))
}
