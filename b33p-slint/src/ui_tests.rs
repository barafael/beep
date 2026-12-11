//! The window's own behaviour, on Slint's headless testing backend: what the Slint code does
//! with the properties Rust sets and the input it gets. (The fluent style, the one Linux builds use.)

use std::cell::Cell;
use std::rc::Rc;

use i_slint_backend_testing::ElementHandle;
use slint::platform::PointerEventButton;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::generated::{
    Account, AppWindow, ChatList, ChatNotify, Composer, ConversationItem, DeliveryState, Groups,
    MessageItem, OpenChat, Panels, Prefs, ReaderItem, Receipts, Screen, StoryItem, Viewer,
};
use crate::rows::Rows;

fn window_with_messages(count: usize) -> (AppWindow, Rc<Rows<MessageItem>>) {
    i_slint_backend_testing::init_no_event_loop();
    let window = AppWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800., 500.));
    window.global::<Account>().set_screen(Screen::Chats);
    let ann = ConversationItem {
        id: "a".into(),
        title: "Ann".into(),
        ..Default::default()
    };
    window
        .global::<ChatList>()
        .set_conversations(ModelRc::new(VecModel::from(vec![ann.clone()])));
    window.global::<ChatList>().set_selected(0);
    window.global::<ChatList>().set_selected_id("a".into());
    window.global::<ChatList>().set_current(ann);
    let messages = Rc::new(Rows::default());
    messages.set_vec(
        (0..count)
            .map(|n| message(&format!("Message {n}")))
            .collect(),
    );
    window
        .global::<OpenChat>()
        .set_messages(messages.clone().into());
    window.show().unwrap();
    settle(&window);
    (window, messages)
}

fn message(text: &str) -> MessageItem {
    MessageItem {
        body: slint::StyledText::from_plain_text(text),
        has_body: true,
        text: text.into(),
        first: true,
        last: true,
        show_time: true,
        ..Default::default()
    }
}

/// Lets layouts, change handlers and timers catch up. Nothing renders here, so the tree is
/// visited each round instead, which makes lists create the rows they show.
fn settle(window: &AppWindow) {
    for _ in 0..20 {
        let _visited = ElementHandle::find_by_accessible_label(window, "").count();
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(20));
        slint::platform::update_timers_and_animations();
    }
}

fn find(window: &AppWindow, label: &str) -> Option<ElementHandle> {
    ElementHandle::find_by_accessible_label(window, label).next()
}

/// Scrolls the message list by `pixels` (positive is towards older messages).
fn scroll(window: &AppWindow, pixels: f32) {
    ElementHandle::find_by_element_id(window, "AppWindow::message-list")
        .next()
        .expect("a chat is open")
        .scroll(0., pixels);
    settle(window);
}

/// The newest of "Message 0" … "Message {count - 1}" on screen.
fn newest_shown(window: &AppWindow, count: usize) -> Option<(usize, ElementHandle)> {
    (0..count)
        .rev()
        .find_map(|n| Some((n, find(window, &format!("Message {n}"))?)))
}

/// A notice (here, a new safety number) is drawn as a line of text of its own, between
/// messages, not as one of the contact's messages.
#[test]
fn a_notice_is_drawn_as_a_line_not_a_message() {
    let (window, messages) = window_with_messages(2);
    let text = "Your safety number with Ann has changed.";
    messages.extend([
        MessageItem {
            notice: true,
            ..message(text)
        },
        message("After"),
    ]);
    settle(&window);
    let notice = find(&window, text).expect("the notice is shown");
    let after = find(&window, "After").expect("so is the next message");
    let before = find(&window, "Message 1").expect("and the one before");
    assert!(before.absolute_position().y < notice.absolute_position().y);
    assert!(notice.absolute_position().y < after.absolute_position().y);
    // Centred in the list, unlike an incoming message, which starts at its left edge.
    let list = ElementHandle::find_by_element_id(&window, "AppWindow::message-list")
        .next()
        .expect("a chat is open");
    let (left, width) = (list.absolute_position().x, list.size().width);
    let offset = |e: &ElementHandle| e.absolute_position().x - left;
    let centre = offset(&notice) + notice.size().width / 2.;
    assert!(
        (centre - width / 2.).abs() < 20.,
        "centred at {centre} in {width}"
    );
    assert!(
        offset(&after) < width * 0.2,
        "a message starts at the left, at {}",
        offset(&after)
    );
    assert!(
        offset(&notice) > offset(&after) + 20.,
        "the notice is indented to the middle"
    );
}

/// The details page offers to mark the safety number verified, or to clear that, and says
/// when it is.
/// A text story's box takes its size from the viewer. The viewer must not take its size from the
/// box in turn (the text's height follows its width), or any click in the viewer, which lays it
/// out, dies of the binding loop.
#[test]
fn a_text_story_can_be_clicked_through() {
    let (window, _messages) = window_with_messages(0);
    let stepped = Rc::new(Cell::new(0));
    window.global::<Panels>().on_step_story({
        let stepped = stepped.clone();
        move |by| stepped.set(stepped.get() + by)
    });
    window.global::<Panels>().set_stories_open(true);
    window.global::<Panels>().set_story(StoryItem {
        shown: true,
        author: "Ferris".into(),
        time: "11:42".into(),
        text_story: true,
        text: "cargo build --release 🦀".into(),
        foreground: slint::Color::from_rgb_u8(255, 255, 255),
        background: slint::Color::from_rgb_u8(43, 138, 96),
        ..Default::default()
    });
    settle(&window);
    find(&window, "Next story")
        .expect("the viewer shows")
        .mock_single_click(PointerEventButton::Left);
    assert_eq!(stepped.get(), 1);
}

/// A story goes on to the next by itself after five seconds, but not while it is held down
/// or paused with Space.
#[test]
fn a_story_goes_on_by_itself() {
    use slint::platform::WindowEvent;
    let (window, _messages) = window_with_messages(0);
    let stepped = Rc::new(Cell::new(0));
    window.global::<Panels>().on_step_story({
        let stepped = stepped.clone();
        move |by| stepped.set(stepped.get() + by)
    });
    let story = |key: &str| StoryItem {
        shown: true,
        key: key.into(),
        title: "Ferris".into(),
        author: "Ferris".into(),
        time: "11:42".into(),
        index: 0,
        count: 2,
        text_story: true,
        text: "cargo build --release 🦀".into(),
        foreground: slint::Color::from_rgb_u8(255, 255, 255),
        background: slint::Color::from_rgb_u8(43, 138, 96),
        ..Default::default()
    };
    window.global::<Panels>().set_story(story("a"));
    window.global::<Panels>().set_stories_open(true);
    let wait = |ms: u64| {
        for _ in 0..ms / 50 {
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(50));
            slint::platform::update_timers_and_animations();
        }
    };
    settle(&window);
    wait(4500);
    assert_eq!(stepped.get(), 0, "not yet");
    wait(1000);
    assert_eq!(stepped.get(), 1, "on after five seconds");

    // The next one starts from nothing; Space pauses it.
    window.global::<Panels>().set_story(story("b"));
    settle(&window);
    let space = SharedString::from(" ");
    window.window().dispatch_event(WindowEvent::KeyPressed {
        text: space.clone(),
    });
    window.window().dispatch_event(WindowEvent::KeyReleased {
        text: space.clone(),
    });
    wait(8000);
    assert_eq!(stepped.get(), 1, "paused");
    window.window().dispatch_event(WindowEvent::KeyPressed {
        text: space.clone(),
    });
    window
        .window()
        .dispatch_event(WindowEvent::KeyReleased { text: space });
    wait(5500);
    assert_eq!(stepped.get(), 2, "going again");
}

/// A message that failed to go out offers to be sent again, from its bubble; one Signal
/// refused doesn't, since sending it again would be refused too.
#[test]
fn a_failed_message_offers_a_retry() {
    let (window, messages) = window_with_messages(3);
    messages.set_row_data(
        1,
        MessageItem {
            key: "2:me".into(),
            outgoing: true,
            delivery: DeliveryState::Failed,
            can_send_again: true,
            ..message("never went out")
        },
    );
    messages.set_row_data(
        2,
        MessageItem {
            key: "3:me".into(),
            outgoing: true,
            delivery: DeliveryState::Failed,
            ..message("refused")
        },
    );
    let retried = Rc::new(std::cell::RefCell::new(None));
    window.global::<OpenChat>().on_retry_send({
        let retried = retried.clone();
        move |key| *retried.borrow_mut() = Some(key)
    });
    settle(&window);
    assert_eq!(
        find(&window, "Send again").into_iter().count(),
        1,
        "only the failed message offers it"
    );
    find(&window, "Send again")
        .expect("offered")
        .mock_single_click(PointerEventButton::Left);
    assert_eq!(retried.borrow().as_deref(), Some("2:me"));
}

/// A message's menu (our own, not Slint's) opens on a right click, sized to its lines, and a
/// line is chosen with the pointer or with the keyboard.
#[test]
fn a_messages_menu_opens_on_a_right_click() {
    let (window, messages) = window_with_messages(1);
    crate::ui::wire_menus(&window);
    messages.set_row_data(
        0,
        MessageItem {
            key: "1:ann".into(),
            ..message("Message 0")
        },
    );
    let deleted = Rc::new(std::cell::RefCell::new(Vec::new()));
    window.global::<OpenChat>().on_delete({
        let deleted = deleted.clone();
        move |key, everyone| deleted.borrow_mut().push((key.to_string(), everyone))
    });
    settle(&window);
    let open_menu = || {
        find(&window, "Message 0")
            .expect("shown")
            .mock_single_click(PointerEventButton::Right);
        settle(&window);
    };

    assert!(find(&window, "Delete for me").is_none(), "closed at first");
    open_menu();
    let line = find(&window, "Delete for me").expect("the menu is open");
    assert!(
        line.size().width > 50. && line.size().height > 10.,
        "{:?}",
        line.size()
    );
    line.mock_single_click(PointerEventButton::Left);
    settle(&window);
    assert_eq!(*deleted.borrow(), [("1:ann".to_string(), false)]);
    assert!(
        find(&window, "Delete for me").is_none(),
        "closed once chosen"
    );

    // Up from none goes to the last line.
    open_menu();
    for key in [slint::platform::Key::UpArrow, slint::platform::Key::Return] {
        let text = slint::SharedString::from(key);
        window
            .window()
            .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        window
            .window()
            .dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    }
    settle(&window);
    assert_eq!(deleted.borrow().len(), 2, "chosen with the keyboard");
}

/// Not a test: a fixed workload for callgrind (`cargo test ... bench_message_list -- --ignored`
/// under `valgrind --tool=callgrind --toggle-collect='*phase_*'`), so that changes to the
/// message list can be compared by instruction count.
#[test]
#[ignore]
fn bench_message_list() {
    let (window, messages) = window_with_messages(300);
    for row in (0..300).step_by(7) {
        let mut item = messages.row_data(row).unwrap();
        item.outgoing = true;
        messages.set_row_data(row, item);
    }
    phase_scroll(&window);
    phase_switch(&window, &messages);
}

/// Scrolls up through the history and back down, which makes and drops rows.
#[inline(never)]
fn phase_scroll(window: &AppWindow) {
    for _ in 0..12 {
        scroll(window, 400.);
    }
    for _ in 0..12 {
        scroll(window, -400.);
    }
}

/// Switches chats twice: every row goes and comes again.
#[inline(never)]
fn phase_switch(window: &AppWindow, messages: &Rc<Rows<MessageItem>>) {
    for round in 0..2 {
        let items: Vec<_> = (0..200)
            .map(|n| message(&format!("Round {round} message {n}")))
            .collect();
        messages.set_vec(items);
        settle(window);
    }
}

#[test]
fn the_safety_number_can_be_marked_verified() {
    let (window, _messages) = window_with_messages(1);
    let asked = Rc::new(Cell::new(None));
    window.global::<Groups>().on_set_verified({
        let asked = asked.clone();
        move |verified| asked.set(Some(verified))
    });
    // Tall enough for the whole details page: the panel makes only what shows.
    window
        .window()
        .set_size(slint::LogicalSize::new(800., 1200.));
    window.global::<Groups>().set_details_open(true);
    window
        .global::<Groups>()
        .set_details_safety_number("12345 67890".into());
    settle(&window);
    assert!(
        find(&window, "Copy").is_some(),
        "the safety number's buttons show"
    );
    assert!(find(&window, "Verified: you compared it with theirs.").is_none());
    find(&window, "Mark as verified")
        .expect("offered")
        .mock_single_click(PointerEventButton::Left);
    assert_eq!(asked.get(), Some(true));

    window.global::<Groups>().set_details_verified(true);
    settle(&window);
    assert!(find(&window, "Verified: you compared it with theirs.").is_some());
    find(&window, "Clear verification")
        .expect("offered once verified")
        .mock_single_click(PointerEventButton::Left);
    assert_eq!(asked.get(), Some(false));
}

/// The control labelled `label` that has `role`: a setting's label is a text of the same name.
fn control(
    window: &AppWindow,
    label: &str,
    role: i_slint_backend_testing::AccessibleRole,
) -> Option<ElementHandle> {
    ElementHandle::find_by_accessible_label(window, label)
        .find(|e| e.accessible_role() == Some(role))
}

/// The details page has the chat's own notification settings beside muting it: they show
/// what Rust set, report a change, and keep following Rust after one (another chat opened).
/// "Show message text" can't be turned on while the app's setting hides the text anyway.
#[test]
fn a_chats_notifications_are_set_on_its_details_page() {
    use i_slint_backend_testing::AccessibleRole;

    let (window, _messages) = window_with_messages(1);
    let changes = Rc::new(Cell::new(0));
    window.global::<ChatNotify>().on_changed({
        let changes = changes.clone();
        move || changes.set(changes.get() + 1)
    });
    // Tall enough for the whole details page: the panel makes only what shows.
    window
        .window()
        .set_size(slint::LogicalSize::new(800., 1200.));
    window.global::<Groups>().set_details_open(true);
    settle(&window);
    let notify = window.global::<ChatNotify>();
    let combo = control(&window, "Notify for", AccessibleRole::Combobox).expect("offered");
    assert_eq!(combo.accessible_value().as_deref(), Some("All messages"));
    notify.set_notify_for(1);
    settle(&window);
    assert_eq!(
        combo.accessible_value().as_deref(),
        Some("Mentions and replies")
    );

    let sound = || control(&window, "Notification sound", AccessibleRole::Switch).expect("offered");
    assert_eq!(sound().accessible_checked(), Some(true));
    sound().mock_single_click(PointerEventButton::Left);
    assert_eq!(changes.get(), 1);
    assert!(!notify.get_sound(), "turned off");
    notify.set_sound(true);
    settle(&window);
    assert_eq!(
        sound().accessible_checked(),
        Some(true),
        "follows what Rust sets after a click"
    );

    let text = || control(&window, "Show message text", AccessibleRole::Switch).expect("offered");
    text().mock_single_click(PointerEventButton::Left);
    assert_eq!(changes.get(), 2);
    assert!(!notify.get_show_text(), "hidden");
    window.global::<Prefs>().set_notification_content(1);
    settle(&window);
    assert_eq!(text().accessible_enabled(), Some(false));
    assert!(find(&window, "Hidden for every chat in Settings").is_some());
}

/// A chat whose verified safety number changed says so where the composer was, and offers to
/// continue (confirming it) or to see the safety number.
#[test]
fn a_changed_safety_number_holds_the_composer() {
    let (window, _messages) = window_with_messages(1);
    let confirmed = Rc::new(std::cell::RefCell::new(None));
    window.global::<Groups>().on_confirm_safety_number({
        let confirmed = confirmed.clone();
        move |id| *confirmed.borrow_mut() = Some(id)
    });
    let opened = Rc::new(Cell::new(false));
    window.global::<Groups>().on_open_details({
        let opened = opened.clone();
        move || opened.set(true)
    });
    let notice = "Your safety number with Ann changed since you verified it. Compare it again, or continue without.";
    assert!(find(&window, notice).is_none());
    let composer_height = || {
        ElementHandle::find_by_element_id(&window, "AppWindow::composer-slot")
            .next()
            .expect("the composer's place")
            .size()
            .height
    };
    assert!(composer_height() > 0.0);
    let changed = ConversationItem {
        id: "a".into(),
        title: "Ann".into(),
        read_only: true,
        safety_changed: true,
        ..Default::default()
    };
    window
        .global::<ChatList>()
        .set_conversations(ModelRc::new(VecModel::from(vec![changed.clone()])));
    window.global::<ChatList>().set_current(changed);
    settle(&window);
    assert!(find(&window, notice).is_some());
    assert_eq!(composer_height(), 0.0, "no composer while it can't send");
    find(&window, "Show safety number")
        .expect("offered")
        .mock_single_click(PointerEventButton::Left);
    assert!(opened.get());
    find(&window, "Continue")
        .expect("offered")
        .mock_single_click(PointerEventButton::Left);
    assert_eq!(confirmed.borrow().as_deref(), Some("a"));
}

/// A group we're invited to says so where the composer would be, and answers the invitation.
#[test]
fn an_invitation_is_answered_in_the_chat() {
    let (window, _messages) = window_with_messages(1);
    let answers = Rc::new(std::cell::RefCell::new(Vec::new()));
    window.global::<Groups>().on_answer_invitation({
        let answers = answers.clone();
        move |id, accept| answers.borrow_mut().push((id.to_string(), accept))
    });
    let text = "You're invited to join this group. Its members see you once you join.";
    assert!(find(&window, text).is_none());
    let club = ConversationItem {
        id: "club".into(),
        title: "Book club".into(),
        group: true,
        left: true,
        invited: true,
        ..Default::default()
    };
    window
        .global::<ChatList>()
        .set_conversations(ModelRc::new(VecModel::from(vec![club.clone()])));
    window.global::<ChatList>().set_selected_id(club.id.clone());
    window.global::<ChatList>().set_current(club);
    settle(&window);
    assert!(find(&window, text).is_some());
    for label in ["Decline", "Accept"] {
        find(&window, label)
            .expect("offered")
            .mock_single_click(PointerEventButton::Left);
    }
    assert_eq!(
        *answers.borrow(),
        [("club".to_string(), false), ("club".to_string(), true)]
    );
}

/// A phone number typed in the chat search offers to message it, which looks it up.
#[test]
fn a_typed_number_can_be_messaged() {
    let (window, _messages) = window_with_messages(1);
    let found = Rc::new(std::cell::RefCell::new(None));
    window.global::<ChatList>().on_find_number({
        let found = found.clone();
        move |number, open| *found.borrow_mut() = Some((number.to_string(), open))
    });
    window
        .global::<ChatList>()
        .set_search_text("+49 151 23456789".into());
    settle(&window);
    assert!(
        find(&window, "Message +49 151 23456789").is_none(),
        "only once it is a number"
    );
    window.global::<ChatList>().set_search_is_number(true);
    settle(&window);
    find(&window, "Message +49 151 23456789")
        .expect("offered")
        .mock_single_click(PointerEventButton::Left);
    assert_eq!(
        *found.borrow(),
        Some(("+49 151 23456789".to_string(), true))
    );
}

#[test]
fn scrolling_to_the_top_asks_for_older_messages() {
    let (window, _messages) = window_with_messages(60);
    window.global::<OpenChat>().set_can_load_older(true);
    let asked = Rc::new(Cell::new(0));
    window.global::<OpenChat>().on_load_older({
        let asked = asked.clone();
        move || asked.set(asked.get() + 1)
    });
    // Opened at the newest messages; nothing older is asked for yet.
    let (newest, _) = newest_shown(&window, 60).expect("messages are shown");
    assert!(newest >= 55, "opened at message {newest}");
    assert_eq!(asked.get(), 0);
    for _ in 0..40 {
        scroll(&window, 400.);
    }
    assert!(find(&window, "Message 0").is_some(), "scrolled to the top");
    assert!(asked.get() > 0);
}

#[test]
fn older_messages_put_in_above_leave_the_view_in_place() {
    let (window, messages) = window_with_messages(60);
    // Away from the bottom, so the list no longer follows new messages.
    for _ in 0..4 {
        scroll(&window, 300.);
    }
    let label = (20..60)
        .map(|n| format!("Message {n}"))
        .find(|label| find(&window, label).is_some())
        .expect("something is shown");
    let before = find(&window, &label).unwrap().absolute_position().y;
    messages.prepend((0..10).map(|n| message(&format!("Older {n}"))).collect());
    settle(&window);
    let after = find(&window, &label)
        .expect("still shown")
        .absolute_position()
        .y;
    assert!(
        (after - before).abs() < 2.,
        "moved from {before} to {after}"
    );
}

/// A long message shows its first lines and "Read more"; a click shows the rest, and a short
/// message has no such link.
#[test]
fn a_long_message_folds_until_read_more() {
    let (window, messages) = window_with_messages(1);
    let long = "Words that go on. ".repeat(60);
    messages.set_vec(vec![
        MessageItem {
            key: "long".into(),
            ..message(&long)
        },
        MessageItem {
            key: "short".into(),
            ..message("Short.")
        },
    ]);
    settle(&window);
    assert!(find(&window, &long).is_some(), "the text is there, folded");
    let more: Vec<_> = ElementHandle::find_by_accessible_label(&window, "Read more").collect();
    assert_eq!(more.len(), 1, "only the long message folds");
    more[0].invoke_accessible_default_action();
    settle(&window);
    assert!(find(&window, "Read more").is_none(), "unfolded");
    assert_eq!(
        ElementHandle::find_by_accessible_label(&window, &long).count(),
        1,
        "the whole text, once"
    );
}

#[test]
fn clicking_a_quote_asks_for_the_quoted_message() {
    let (window, messages) = window_with_messages(2);
    let opened = Rc::new(std::cell::RefCell::new(None));
    window.global::<OpenChat>().on_open_quote({
        let opened = opened.clone();
        move |key| *opened.borrow_mut() = Some(key)
    });
    messages.set_vec(vec![
        message("The question"),
        MessageItem {
            key: "answer".into(),
            quote_author: "Ann".into(),
            quote_text: "The question".into(),
            ..message("The answer")
        },
    ]);
    settle(&window);
    find(&window, "Show the quoted message from Ann")
        .expect("the quote is a button")
        .mock_single_click(PointerEventButton::Left);
    assert_eq!(opened.borrow().as_deref(), Some("answer"));
}

#[test]
fn clicking_a_mention_candidate_picks_it() {
    let (window, _messages) = window_with_messages(3);
    let picked = Rc::new(Cell::new(None));
    window.global::<Composer>().on_pick_mention({
        let picked = picked.clone();
        move |index| picked.set(Some(index))
    });
    let names: Vec<SharedString> = vec!["Ann".into(), "Andrea".into()];
    window
        .global::<Composer>()
        .set_mention_candidates(ModelRc::new(VecModel::from(names)));
    settle(&window);
    find(&window, "@Andrea")
        .expect("listed")
        .mock_single_click(PointerEventButton::Left);
    assert_eq!(picked.get(), Some(1));
    assert_eq!(
        window
            .global::<Composer>()
            .get_mention_candidates()
            .row_count(),
        2
    );
}

#[test]
fn a_composition_reaches_rust_before_it_is_committed() {
    use i_slint_core::input::{InternalKeyEvent, KeyEventType};
    use i_slint_core::platform::WindowEvent;
    let (window, _messages) = window_with_messages(3);
    let told = Rc::new(Cell::new(0));
    window.global::<Composer>().on_composing_edited({
        let told = told.clone();
        move || told.set(told.get() + 1)
    });
    ElementHandle::find_by_element_id(&window, "AppWindow::composer")
        .next()
        .expect("composer")
        .mock_single_click(PointerEventButton::Left);
    settle(&window);
    window.global::<Composer>().set_draft("@".into());
    // As a backend hands on an input method's composition: "홍", not yet committed.
    let compose = |preedit: &str| {
        let event = InternalKeyEvent {
            event_type: KeyEventType::UpdateComposition,
            preedit_text: preedit.into(),
            ..Default::default()
        };
        window.window().dispatch_event(WindowEvent::internal(event));
        settle(&window);
    };
    compose("호");
    compose("홍");
    assert_eq!(window.global::<Composer>().get_composing(), "홍");
    assert_eq!(
        window.global::<Composer>().get_draft(),
        "@",
        "not in the draft yet"
    );
    assert_eq!(told.get(), 2, "told of each change");
    compose("");
    assert_eq!(window.global::<Composer>().get_composing(), "");
    assert_eq!(told.get(), 3);
}

#[test]
fn forwarding_goes_to_the_clicked_chat_once_confirmed() {
    let (window, _messages) = window_with_messages(3);
    let to = Rc::new(std::cell::RefCell::new(None));
    window.global::<Panels>().on_forward_to({
        let to = to.clone();
        move |id| *to.borrow_mut() = Some(id)
    });
    let target = |id: &str, title: &str| ConversationItem {
        id: id.into(),
        title: title.into(),
        ..Default::default()
    };
    window
        .global::<Panels>()
        .set_forward_targets(ModelRc::new(VecModel::from(vec![
            target("b", "Bob"),
            target("c", "Carol"),
        ])));
    window.global::<Panels>().set_forwarding(true);
    settle(&window);
    find(&window, "Carol")
        .expect("listed")
        .mock_single_click(PointerEventButton::Left);
    settle(&window);
    assert_eq!(*to.borrow(), None, "asks first");
    assert!(find(&window, "Forward to Carol?").is_some());
    find(&window, "Forward")
        .expect("confirmable")
        .mock_single_click(PointerEventButton::Left);
    assert_eq!(to.borrow().as_deref(), Some("c"));
}

#[test]
fn picked_messages_get_a_bar_to_act_on_them() {
    let (window, _messages) = window_with_messages(3);
    let cleared = Rc::new(Cell::new(false));
    window.global::<OpenChat>().on_clear_selection({
        let cleared = cleared.clone();
        move || cleared.set(true)
    });
    assert!(find(&window, "Clear selection").is_none());
    window.global::<OpenChat>().set_selected_count(2);
    settle(&window);
    assert!(find(&window, "2 messages selected").is_some());
    assert!(
        find(&window, "Forward selected").is_none(),
        "not until all can go"
    );
    window.global::<OpenChat>().set_can_forward_selection(true);
    settle(&window);
    assert!(find(&window, "Forward selected").is_some());
    find(&window, "Clear selection")
        .expect("a way out")
        .mock_single_click(PointerEventButton::Left);
    assert!(cleared.get());
}

#[test]
fn jumping_brings_the_row_into_view() {
    let (window, _messages) = window_with_messages(60);
    assert!(find(&window, "Message 10").is_none());
    window.global::<OpenChat>().set_jump_row(10);
    window.global::<OpenChat>().set_jump_serial(1);
    settle(&window);
    assert!(find(&window, "Message 10").is_some());
}

#[test]
fn clicking_a_search_result_shows_it() {
    let (window, _messages) = window_with_messages(3);
    let shown = Rc::new(Cell::new(None));
    window.global::<Panels>().on_show_result({
        let shown = shown.clone();
        move |index| shown.set(Some(index))
    });
    window.global::<Panels>().set_chat_search_open(true);
    window
        .global::<Panels>()
        .set_chat_search_text("moon".into());
    let result = |text: &str| crate::generated::SearchResult {
        sender: "Ann".into(),
        when: "Oct 2".into(),
        text: text.into(),
        snippet: slint::StyledText::from_plain_text(text),
    };
    window
        .global::<Panels>()
        .set_search_results(ModelRc::new(VecModel::from(vec![
            result("the moon"),
            result("a moon rising"),
        ])));
    settle(&window);
    find(&window, "a moon rising")
        .expect("listed")
        .mock_single_click(PointerEventButton::Left);
    assert_eq!(shown.get(), Some(1));
}

/// A message's text is selected by dragging across it and copied with Ctrl+C; selecting in
/// another message drops the first one's selection, so Ctrl+C copies only the newer one.
#[test]
fn ctrl_c_copies_the_text_selected_in_one_message() {
    use slint::platform::{Key, WindowEvent};
    let (window, _messages) = window_with_messages(3);
    let drag_across = |label: &str| {
        let text = find(&window, label).expect("shown");
        let (at, size) = (text.absolute_position(), text.size());
        let y = at.y + size.height / 2.;
        let button = PointerEventButton::Left;
        let position = slint::LogicalPosition::new(at.x + 1., y);
        window
            .window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        let position = slint::LogicalPosition::new(at.x + size.width - 1., y);
        window
            .window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        window
            .window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        settle(&window);
    };
    let with_control = |text: &str| {
        let control = SharedString::from(char::from(Key::Control));
        window.window().dispatch_event(WindowEvent::KeyPressed {
            text: control.clone(),
        });
        window
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.into() });
        window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text: text.into() });
        window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text: control });
        settle(&window);
    };
    // As Rust does when the clipboard holds text, not files.
    window.global::<Composer>().on_paste({
        let window = window.as_weak();
        move || {
            let window = window.unwrap();
            let composer = window.global::<Composer>();
            composer.set_paste_text(composer.get_paste_text() + 1);
        }
    });
    // Pastes the clipboard into an empty composer, to read it.
    let pasted = || {
        window.global::<Composer>().set_draft("".into());
        ElementHandle::find_by_element_id(&window, "AppWindow::composer")
            .next()
            .expect("composer")
            .mock_single_click(PointerEventButton::Left);
        settle(&window);
        with_control("v");
        window.global::<Composer>().get_draft()
    };

    drag_across("Message 1");
    with_control("c");
    assert_eq!(pasted(), "Message 1");

    drag_across("Message 1");
    drag_across("Message 2");
    with_control("c");
    assert_eq!(pasted(), "Message 2");
}

#[test]
fn shortcuts_reach_rust_from_the_composer() {
    use slint::platform::{Key, WindowEvent};
    let (window, _messages) = window_with_messages(3);
    let pressed = Rc::new(std::cell::RefCell::new(Vec::new()));
    window.on_shortcut({
        let pressed = pressed.clone();
        move |key, control, alt, shift| {
            pressed
                .borrow_mut()
                .push((key.to_string(), control, alt, shift));
            key == "k"
        }
    });
    // Typing in the composer.
    ElementHandle::find_by_element_id(&window, "AppWindow::composer")
        .next()
        .expect("composer")
        .mock_single_click(PointerEventButton::Left);
    settle(&window);
    let key = |text: SharedString| {
        window
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    };
    let control = SharedString::from(char::from(Key::Control));
    window.window().dispatch_event(WindowEvent::KeyPressed {
        text: control.clone(),
    });
    key("k".into());
    window
        .window()
        .dispatch_event(WindowEvent::KeyReleased { text: control });
    key("x".into());
    settle(&window);
    let pressed = pressed.borrow();
    assert!(pressed.contains(&("k".into(), true, false, false)));
    // Not a shortcut: it reaches the composer.
    assert!(pressed.contains(&("x".into(), false, false, false)));
    assert_eq!(window.global::<Composer>().get_draft(), "x");
}

/// Only the opening: the testing backend doesn't lay out a popup's contents (that happens when
/// it is drawn), so the stickers in it can't be found.
#[test]
fn the_sticker_button_asks_for_the_packs() {
    let (window, _messages) = window_with_messages(3);
    let opened = Rc::new(Cell::new(false));
    window.global::<Composer>().on_open_stickers({
        let opened = opened.clone();
        move || opened.set(true)
    });
    find(&window, "Stickers")
        .expect("sticker button")
        .mock_single_click(PointerEventButton::Left);
    settle(&window);
    assert!(opened.get());
    assert_eq!(
        i_slint_core::window::WindowInner::from_pub(window.window())
            .active_popups()
            .len(),
        1,
        "the picker is open"
    );
}

/// Screen readers hear a chat row as one item that says what matters, and can open it.
#[test]
fn chat_rows_speak_for_themselves() {
    let (window, _messages) = window_with_messages(3);
    let selected = Rc::new(std::cell::RefCell::new(None));
    window.global::<ChatList>().on_select({
        let selected = selected.clone();
        move |id| *selected.borrow_mut() = Some(id)
    });
    window.global::<ChatList>().set_selected(-1);
    window
        .global::<ChatList>()
        .set_selected_id(SharedString::new());
    window
        .global::<ChatList>()
        .set_conversations(ModelRc::new(VecModel::from(vec![ConversationItem {
            id: "b".into(),
            title: "Bob".into(),
            unread: 2,
            muted: true,
            preview: "See you".into(),
            ..Default::default()
        }])));
    settle(&window);
    let row = find(&window, "Bob, 2 unread, muted, See you").expect("one item says it all");
    row.invoke_accessible_default_action();
    assert_eq!(selected.borrow().as_deref(), Some("b"));
}

/// What ui.rs makes of the chat state: here, how far our messages got, and that every one
/// that failed says so, not only a run's last.
#[test]
fn the_window_shows_the_chat_state() {
    use b33p_core::state::{ChatState, Update};
    use b33p_core::{ChatMessage, ChatSettings, Conversation, ConversationId, Event, Unsent};

    i_slint_backend_testing::init_no_event_loop();
    let window = AppWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800., 500.));
    crate::ui::set_up_models(&window);
    let ann = ConversationId::contact("ann");
    let mut chat = ChatState::default();
    chat.apply(Event::Linked {
        account: "me".into(),
        service_id: "me".into(),
    });
    chat.apply(Event::Synced);
    chat.apply(Event::Conversations(vec![Conversation {
        id: ann.clone(),
        title: "Ann".into(),
        settings: ChatSettings {
            accepted: true,
            ..ChatSettings::default()
        },
        ..Conversation::default()
    }]));
    chat.select(&ann);
    let ours = |body: &str, timestamp, unsent| ChatMessage {
        conversation: ann.clone(),
        sender_id: "me".into(),
        sender: "You".into(),
        body: body.into(),
        timestamp,
        outgoing: true,
        unsent,
        ..ChatMessage::default()
    };
    let now = b33p_core::now_millis();
    chat.apply(Event::History {
        conversation: ann.clone(),
        messages: vec![
            ours("first try", now - 3000, Some(Unsent::Failed)),
            ours("second try", now - 2000, Some(Unsent::Failed)),
            ours("went out", now - 1000, None),
        ],
        reactions: Vec::new(),
        older: None,
    });
    crate::ui::render(
        &window,
        &chat,
        &crate::Images::default(),
        Update {
            screen: true,
            ..Update::reset()
        },
        true,
    );
    window.show().unwrap();
    settle(&window);

    let delivery: Vec<_> = window
        .global::<OpenChat>()
        .get_messages()
        .iter()
        .map(|m| m.delivery)
        .collect();
    assert_eq!(
        delivery,
        [
            DeliveryState::Failed,
            DeliveryState::Failed,
            DeliveryState::Sent
        ]
    );
    assert_eq!(
        ElementHandle::find_by_accessible_label(&window, "Send again").count(),
        2,
        "each failed message offers a retry"
    );
}

/// A recent message's time says how long ago it was, in the chat and in the list, and moves on
/// with the clock when its row is redrawn (as the half-minute timer does).
#[test]
fn recent_times_move_on_with_the_clock() {
    use b33p_core::state::{ChatState, Clock, Update};
    use b33p_core::{ChatMessage, ChatSettings, Conversation, ConversationId, Event};

    i_slint_backend_testing::init_no_event_loop();
    let window = AppWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800., 500.));
    crate::ui::set_up_models(&window);
    let start = 1_700_000_000_000;
    let clock = Clock::fixed(start);
    let ann = ConversationId::contact("ann");
    let mut chat = ChatState::default();
    chat.set_clock(clock.clone());
    chat.apply(Event::Linked {
        account: "me".into(),
        service_id: "me".into(),
    });
    chat.apply(Event::Synced);
    chat.apply(Event::Conversations(vec![Conversation {
        id: ann.clone(),
        title: "Ann".into(),
        settings: ChatSettings {
            accepted: true,
            ..ChatSettings::default()
        },
        ..Conversation::default()
    }]));
    chat.select(&ann);
    chat.apply(Event::History {
        conversation: ann.clone(),
        messages: vec![ChatMessage {
            conversation: ann.clone(),
            sender_id: "ann".into(),
            sender: "Ann".into(),
            body: "hi".into(),
            timestamp: start - 30_000,
            ..ChatMessage::default()
        }],
        reactions: Vec::new(),
        older: None,
    });
    let images = crate::Images::default();
    crate::ui::render(
        &window,
        &chat,
        &images,
        Update {
            screen: true,
            ..Update::reset()
        },
        true,
    );
    window.show().unwrap();
    settle(&window);
    let times = |window: &AppWindow| {
        let row = window
            .global::<OpenChat>()
            .get_messages()
            .row_data(0)
            .unwrap();
        let listed = window
            .global::<ChatList>()
            .get_conversations()
            .row_data(0)
            .unwrap();
        (row.time.to_string(), listed.time.to_string())
    };
    assert_eq!(times(&window), ("now".into(), "now".into()));

    clock.set(start + 5 * 60_000);
    let update = chat.note_recent();
    crate::ui::render(&window, &chat, &images, update, false);
    settle(&window);
    assert_eq!(times(&window), ("5 min".into(), "5 min".into()));
}

/// In a group, the members who read up to a message show under it, the first three by picture
/// and the rest counted, and a screen reader hears all of them; a message nobody read up to has
/// none.
#[test]
fn readers_show_under_a_message() {
    let (window, messages) = window_with_messages(2);
    let reader = |name: &str| ReaderItem {
        name: name.into(),
        initials: name[..1].into(),
        ..Default::default()
    };
    messages.set_row_data(
        1,
        MessageItem {
            outgoing: true,
            readers: ModelRc::new(VecModel::from(vec![
                reader("Ann"),
                reader("Bob"),
                reader("Cid"),
            ])),
            more_readers: 2,
            readers_label: "Read by Ann, Bob and 3 others".into(),
            ..message("Slint it is, then.")
        },
    );
    settle(&window);
    assert_eq!(
        ElementHandle::find_by_accessible_label(&window, "Read by Ann, Bob and 3 others").count(),
        1,
        "under the one message they read up to"
    );
    assert_eq!(
        ElementHandle::find_by_accessible_label(&window, "+2").count(),
        1,
        "the rest counted"
    );
}

/// A message's info opens over the chat, gathering first, then naming each recipient with how
/// far it got (who read it first); Esc's way out closes it.
#[test]
fn a_message_s_info_lists_its_receipts() {
    use b33p_core::state::{ChatState, Update};
    use b33p_core::{
        ChatMessage, ChatSettings, Conversation, ConversationId, Event, MessageInfo, Person,
        Receipt,
    };

    i_slint_backend_testing::init_no_event_loop();
    let window = AppWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800., 600.));
    crate::ui::set_up_models(&window);
    let ann = ConversationId::contact("ann");
    let mut chat = ChatState::default();
    chat.apply(Event::Linked {
        account: "me".into(),
        service_id: "me".into(),
    });
    chat.apply(Event::Synced);
    chat.apply(Event::Conversations(vec![Conversation {
        id: ann.clone(),
        title: "Ann".into(),
        settings: ChatSettings {
            accepted: true,
            ..ChatSettings::default()
        },
        ..Conversation::default()
    }]));
    chat.select(&ann);
    let sent = b33p_core::now_millis() - 60_000;
    chat.apply(Event::History {
        conversation: ann.clone(),
        messages: vec![ChatMessage {
            conversation: ann.clone(),
            sender_id: "me".into(),
            sender: "You".into(),
            body: "hello".into(),
            timestamp: sent,
            outgoing: true,
            ..ChatMessage::default()
        }],
        reactions: Vec::new(),
        older: None,
    });
    let images = crate::Images::default();
    let draw = |chat: &ChatState, update| {
        crate::ui::render(&window, chat, &images, update, true);
        settle(&window);
    };
    draw(
        &chat,
        Update {
            screen: true,
            ..Update::reset()
        },
    );
    window.show().unwrap();
    let Some(b33p_core::Command::LoadMessageInfo { target, .. }) = chat.open_message_info(0) else {
        panic!("ours, and sent");
    };
    draw(&chat, Update::default());
    assert!(find(&window, "Gathering the receipts").is_some());

    let person = |name: &str| Person {
        service_id: name.to_lowercase(),
        name: name.into(),
    };
    chat.apply(Event::MessageInfo {
        conversation: ann,
        target,
        info: MessageInfo {
            recipients: vec![
                Receipt {
                    person: person("Bob"),
                    delivered_at: None,
                    read_at: None,
                },
                Receipt {
                    person: person("Ann"),
                    delivered_at: Some(sent + 1000),
                    read_at: Some(sent + 2000),
                },
            ],
        },
    });
    draw(&chat, Update::default());
    assert!(find(&window, "Gathering the receipts").is_none());
    let names: Vec<String> = window
        .global::<Receipts>()
        .get_recipients()
        .iter()
        .map(|r| r.name.to_string())
        .collect();
    assert_eq!(names, ["Ann", "Bob"], "who read it first");
    assert!(find(&window, "Bob: Sent").is_some());

    chat.close_message_info();
    draw(&chat, Update::default());
    assert!(!window.global::<Receipts>().get_open());
}

/// Pictures sent together show as a grid, each opening itself; past five, the last cell counts
/// the rest.
#[test]
fn an_album_opens_the_picture_clicked() {
    use crate::generated::AttachmentItem;

    let (window, messages) = window_with_messages(2);
    let pixel = slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1));
    let album = |n: usize, shown: usize| -> ModelRc<AttachmentItem> {
        let cells: Vec<AttachmentItem> = (0..shown)
            .map(|i| AttachmentItem {
                id: format!("p{}", i + 1).into(),
                inline: true,
                picture: pixel.clone(),
                x: (i % 2) as f32 * 141.,
                y: (i / 2) as f32 * 141.,
                width: 139.,
                height: 139.,
                more: if i + 1 == shown {
                    (n - shown) as i32
                } else {
                    0
                },
                ..Default::default()
            })
            .collect();
        ModelRc::new(VecModel::from(cells))
    };
    let item = |key: &str, n, shown, height| MessageItem {
        key: key.into(),
        album: album(n, shown),
        album_count: n as i32,
        album_width: 280.,
        album_height: height,
        has_body: false,
        ..message("")
    };
    messages.set_vec(vec![item("four", 4, 4, 280.)]);
    let opened = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    window.global::<OpenChat>().on_open_attachment({
        let opened = opened.clone();
        move |id| opened.borrow_mut().push(id.into())
    });
    settle(&window);
    find(&window, "Open picture 3 of 4")
        .expect("the third cell")
        .invoke_accessible_default_action();
    assert_eq!(*opened.borrow(), ["p3"]);
    messages.set_vec(vec![item("seven", 7, 5, 421.)]);
    settle(&window);
    assert_eq!(
        ElementHandle::find_by_accessible_label(&window, "+2").count(),
        1,
        "seven pictures: five cells, the last counting two more"
    );
}

/// Which frame shows when: each for its delay in 16 ms steps, over the whole loop; a loop too
/// long is cut short.
#[test]
fn frames_follow_their_delays() {
    assert_eq!(crate::frame_ticks(&[32, 48, 16]), [0, 0, 1, 1, 1, 2]);
    assert_eq!(crate::frame_ticks(&[]), [0]);
    assert_eq!(
        crate::frame_ticks(&[60_000, 100]).len(),
        crate::LONGEST_LOOP_MS.div_ceil(crate::TICK_MS) as usize
    );
}

/// An animated sticker plays by the clock; it holds still with reduced motion, and while the
/// window doesn't have the focus.
#[test]
fn an_animated_sticker_plays_while_it_may() {
    use crate::generated::{AttachmentItem, Motion};

    let (window, messages) = window_with_messages(1);
    let frame = || slint::Image::from_rgba8(slint::SharedPixelBuffer::new(2, 2));
    let sticker = AttachmentItem {
        id: "sticker".into(),
        inline: true,
        picture: frame(),
        frames: ModelRc::new(VecModel::from(vec![frame(), frame(), frame()])),
        ticks: ModelRc::new(VecModel::from(crate::frame_ticks(&[100, 100, 100]))),
        width: 128.,
        height: 128.,
        ..Default::default()
    };
    messages.set_vec(vec![MessageItem {
        attachments: ModelRc::new(VecModel::from(vec![sticker])),
        has_body: false,
        ..message("")
    }]);
    settle(&window);
    let shown = || -> std::collections::BTreeSet<String> {
        (0..12)
            .map(|_| {
                i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(25));
                slint::platform::update_timers_and_animations();
                find(&window, "Animated sticker")
                    .and_then(|e| e.accessible_value())
                    .unwrap_or_default()
                    .to_string()
            })
            .collect()
    };
    assert_eq!(shown().len(), 3, "every frame in turn");
    window.global::<Motion>().set_scale(0.);
    assert_eq!(
        shown().into_iter().collect::<Vec<_>>(),
        ["0"],
        "reduced motion"
    );
    window.global::<Motion>().set_scale(1.);
    window.global::<Motion>().set_focused(false);
    assert_eq!(
        shown().into_iter().collect::<Vec<_>>(),
        ["0"],
        "not focused"
    );
}

/// The chat list follows events row by row: a chat with a new message moves to the top with
/// its new preview, and the rows it passed move down.
#[test]
fn the_chat_list_follows_events() {
    use b33p_core::state::{ChatState, Update};
    use b33p_core::{ChatMessage, ChatSettings, Conversation, ConversationId, Event};

    i_slint_backend_testing::init_no_event_loop();
    let window = AppWindow::new().unwrap();
    crate::ui::set_up_models(&window);
    let mut chat = ChatState::default();
    chat.apply(Event::Linked {
        account: "me".into(),
        service_id: "me".into(),
    });
    chat.apply(Event::Synced);
    let person = |name: &str| Conversation {
        id: ConversationId::contact(name),
        title: name.into(),
        settings: ChatSettings {
            accepted: true,
            ..ChatSettings::default()
        },
        ..Conversation::default()
    };
    chat.apply(Event::Conversations(vec![
        person("ann"),
        person("bob"),
        person("cid"),
    ]));
    let from = |name: &str, body: &str, timestamp| {
        Event::Message(ChatMessage {
            conversation: ConversationId::contact(name),
            sender_id: name.into(),
            sender: name.into(),
            body: body.into(),
            timestamp,
            ..ChatMessage::default()
        })
    };
    chat.apply_all([
        from("ann", "a", 3),
        from("bob", "b", 2),
        from("cid", "c", 1),
    ]);
    let images = crate::Images::default();
    crate::ui::render(&window, &chat, &images, Update::reset(), true);
    let rows = || -> Vec<(String, String)> {
        window
            .global::<ChatList>()
            .get_conversations()
            .iter()
            .map(|c| (c.title.to_string(), c.preview.to_string()))
            .collect()
    };
    assert_eq!(rows()[0].0, "ann");

    let update = chat.apply(from("cid", "newest", 4));
    crate::ui::render(&window, &chat, &images, update, false);
    let titles: Vec<_> = rows().into_iter().map(|(title, _)| title).collect();
    assert_eq!(titles, ["cid", "ann", "bob"]);
    assert!(rows()[0].1.contains("newest"), "{:?}", rows()[0]);
}

/// A failure has its own screen, with what can be done about it; deleting the data asks first.
#[test]
fn a_failure_offers_a_way_out() {
    use b33p_core::state::{ChatState, Update};
    use b33p_core::{Event, Failure};

    i_slint_backend_testing::init_no_event_loop();
    let window = AppWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800., 500.));
    crate::ui::set_up_models(&window);
    let mut chat = ChatState::default();
    chat.apply(Event::Failed {
        failure: Failure::KeyMissing,
        message: "The key is missing.".into(),
    });
    crate::ui::render(
        &window,
        &chat,
        &crate::Images::default(),
        Update {
            screen: true,
            ..Update::reset()
        },
        true,
    );
    let retried = Rc::new(Cell::new(false));
    window.global::<Account>().on_retry({
        let retried = retried.clone();
        move || retried.set(true)
    });
    let started_over = Rc::new(Cell::new(false));
    window.global::<Account>().on_start_over({
        let started_over = started_over.clone();
        move || started_over.set(true)
    });
    window.show().unwrap();
    settle(&window);

    assert_eq!(window.global::<Account>().get_screen(), Screen::Failed);
    assert!(find(&window, "The key is missing.").is_some());
    assert!(
        find(&window, "Use a password instead").is_none(),
        "only for a locked keyring"
    );
    find(&window, "Try again")
        .unwrap()
        .mock_single_click(PointerEventButton::Left);
    assert!(retried.get());

    find(&window, "Start over…")
        .unwrap()
        .mock_single_click(PointerEventButton::Left);
    settle(&window);
    assert!(!started_over.get(), "not before it is confirmed");
    find(&window, "Delete and start over")
        .unwrap()
        .mock_single_click(PointerEventButton::Left);
    settle(&window);
    assert!(started_over.get());
    assert!(find(&window, "Delete and start over").is_none());
}

/// A long error wraps in the banner instead of being cut off after a line.
#[test]
fn a_long_error_wraps() {
    let (window, _) = window_with_messages(1);
    let long = "This device was removed from your Signal account. Scan the code to link it \
                again; the messages here are kept.";
    window
        .window()
        .set_size(slint::LogicalSize::new(400., 500.));
    window.global::<Account>().set_error(long.into());
    settle(&window);
    let text = find(&window, long).expect("the banner shows it");
    assert!(text.size().height > 30., "one line only: {:?}", text.size());
}

/// The error banner offers to try again only when that may work.
#[test]
fn the_error_offers_to_try_again_when_that_may_work() {
    let (window, _) = window_with_messages(1);
    let account = window.global::<Account>();
    account.set_error("Couldn't reach Signal.".into());
    settle(&window);
    assert!(find(&window, "Dismiss").is_some(), "the banner shows");
    assert!(find(&window, "Try again").is_none());

    account.set_can_retry_error(true);
    let retried = Rc::new(Cell::new(false));
    account.on_retry_error({
        let retried = retried.clone();
        move || retried.set(true)
    });
    settle(&window);
    find(&window, "Try again")
        .expect("offered")
        .mock_single_click(PointerEventButton::Left);
    assert!(retried.get());
}

/// Each accent offered in Settings is the one of `Accent::ALL` at its place, named alike, and
/// picking it colours the window and is reported; Rust setting it back is shown too.
#[test]
fn the_accent_colour_is_picked_from_swatches() {
    use b33p_core::settings::Accent;
    use i_slint_backend_testing::AccessibleRole;

    let (window, _) = window_with_messages(1);
    window
        .window()
        .set_size(slint::LogicalSize::new(800., 4000.));
    let prefs = window.global::<Prefs>();
    prefs.set_settings_open(true);
    settle(&window);
    let system = window.get_accent();
    let system_palette = window.get_palette_accent();
    assert_eq!(window.get_system_accent(), system);
    let changes = Rc::new(Cell::new(0));
    prefs.on_settings_changed({
        let changes = changes.clone();
        move || changes.set(changes.get() + 1)
    });
    let mut colours = vec![system];
    let mut palette_colours = vec![system_palette];
    for (index, accent) in Accent::ALL.iter().enumerate() {
        let name = format!("{accent:?}");
        let swatch = control(&window, &name, AccessibleRole::RadioButton)
            .unwrap_or_else(|| panic!("a swatch for {name}"));
        swatch.invoke_accessible_default_action();
        settle(&window);
        assert_eq!(prefs.get_accent(), index as i32, "{name}");
        assert_eq!(swatch.accessible_checked(), Some(true), "{name}");
        assert_eq!(
            window.get_system_accent(),
            system,
            "System swatch keeps the desktop's accent after picking {name}"
        );
        colours.push(window.get_accent());
        palette_colours.push(window.get_palette_accent());
    }
    assert_eq!(changes.get(), Accent::ALL.len());
    assert_eq!(colours[1], system, "System is the style's");
    assert_eq!(
        palette_colours[1], system_palette,
        "System restores Palette"
    );
    let mut chosen = colours[2..].to_vec();
    chosen.dedup();
    assert_eq!(chosen.len(), Accent::ALL.len() - 1, "each its own colour");
    let mut chosen_palette = palette_colours[2..].to_vec();
    chosen_palette.dedup();
    assert_eq!(
        chosen_palette.len(),
        Accent::ALL.len() - 1,
        "Palette.accent-background follows each chosen accent"
    );
    assert_eq!(
        window.get_accent(),
        slint::Color::from_rgb_u8(0x6f, 0x83, 0x96),
        "slate, the last"
    );
    assert_ne!(window.get_palette_accent(), system_palette);

    prefs.set_accent(0);
    settle(&window);
    assert_eq!(window.get_accent(), system);
    assert_eq!(window.get_palette_accent(), system_palette);
    let checked = |name| {
        control(&window, name, AccessibleRole::RadioButton)
            .and_then(|swatch| swatch.accessible_checked())
    };
    assert_eq!(checked("System"), Some(true));
    assert_eq!(checked("Slate"), Some(false));
}

/// Settings lead to the issue tracker.
#[test]
fn settings_say_where_to_report_a_problem() {
    let (window, _) = window_with_messages(1);
    // Tall enough for the whole page: what is scrolled away isn't there to find.
    window
        .window()
        .set_size(slint::LogicalSize::new(800., 4000.));
    window.global::<Prefs>().set_settings_open(true);
    settle(&window);
    let opened = Rc::new(std::cell::RefCell::new(String::new()));
    window.global::<Account>().on_open_url({
        let opened = opened.clone();
        move |url| *opened.borrow_mut() = url.into()
    });
    find(&window, "Report…")
        .expect("a button to report a problem")
        .invoke_accessible_default_action();
    assert!(
        opened.borrow().ends_with("/issues/new"),
        "{}",
        opened.borrow()
    );
}

/// An update found is offered above the chat list and in Settings, only by a build that can
/// update itself.
#[test]
fn an_update_is_offered_only_where_updating_works() {
    let (window, _) = window_with_messages(1);
    window
        .window()
        .set_size(slint::LogicalSize::new(800., 4000.));
    let prefs = window.global::<Prefs>();
    prefs.set_update_offer("9.9.9".into());
    prefs.set_settings_open(true);
    settle(&window);
    assert!(find(&window, "Update and restart").is_none());

    prefs.set_update_supported(true);
    settle(&window);
    let offered = ElementHandle::find_by_accessible_label(&window, "Update and restart").count();
    assert_eq!(offered, 2, "above the chat list and in Settings");
    let asked = Rc::new(Cell::new(false));
    prefs.on_update_now({
        let asked = asked.clone();
        move || asked.set(true)
    });
    find(&window, "Update and restart")
        .expect("offered")
        .invoke_accessible_default_action();
    assert!(asked.get());

    prefs.set_update_offer("".into());
    settle(&window);
    assert!(find(&window, "Update and restart").is_none());
}

/// A button that is only an icon says what it does when the pointer rests on it.
#[test]
fn icon_buttons_have_tooltips() {
    use slint::platform::WindowEvent;
    let (window, _) = window_with_messages(1);
    let shown = |window: &AppWindow| {
        i_slint_core::window::WindowInner::from_pub(window.window())
            .active_popups()
            .len()
    };
    let button = find(&window, "Search this chat").expect("the chat header's button");
    let at = button.absolute_position();
    let size = button.size();
    let centre = slint::LogicalPosition::new(at.x + size.width / 2., at.y + size.height / 2.);
    assert_eq!(shown(&window), 0);
    window
        .window()
        .dispatch_event(WindowEvent::PointerMoved { position: centre });
    settle(&window);
    // Resting there, moving a little, as a hand does.
    window.window().dispatch_event(WindowEvent::PointerMoved {
        position: slint::LogicalPosition::new(centre.x + 1., centre.y),
    });
    for _ in 0..10 {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(200));
        slint::platform::update_timers_and_animations();
    }
    assert!(shown(&window) > 0, "a tooltip shows");
}

/// An emoji goes where the caret is, in place of what is selected, and the caret after it;
/// offsets inside a character or past the end don't split or overrun the draft.
#[test]
fn an_emoji_goes_where_the_caret_is() {
    use crate::ui::splice;
    assert_eq!(splice("Hi you", "👋", 2, 2), ("Hi👋 you".into(), 6));
    assert_eq!(splice("Hi you", "👋", 3, 6), ("Hi 👋".into(), 7));
    assert_eq!(splice("Hi you", "👋", 6, 3), ("Hi 👋".into(), 7));
    assert_eq!(splice("", "👋", 0, 0), ("👋".into(), 4));
    assert_eq!(splice("é", "x", 1, 1), ("xé".into(), 1));
    assert_eq!(splice("ab", "x", 99, 99), ("abx".into(), 3));
    assert_eq!(splice("ab", "x", -5, 1), ("xb".into(), 1));
}

/// A chat with Ann holding two photos, their pictures downloaded, drawn into a window whose
/// picture clicks and viewer callbacks do what `ui::viewer` wires them to; and the commands
/// they sent.
#[allow(clippy::type_complexity)]
fn window_with_photos() -> (
    AppWindow,
    Rc<std::cell::RefCell<b33p_core::state::ChatState>>,
    Rc<std::cell::RefCell<Vec<b33p_core::Command>>>,
    Rc<Cell<std::time::Duration>>,
) {
    use b33p_core::state::{ChatState, Update};
    use b33p_core::{
        Attachment, AttachmentContent, AttachmentId, AttachmentKind, ChatMessage, ChatSettings,
        Conversation, ConversationId, Event, Picture,
    };
    use std::cell::RefCell;

    i_slint_backend_testing::init_no_event_loop();
    let window = AppWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800., 500.));
    crate::ui::set_up_models(&window);
    // The wheel's clock, which only the test moves: the tree walks of `settle` take long
    // enough in a debug build to outlast the wheel's hold at 100%.
    let clock = Rc::new(Cell::new(std::time::Duration::ZERO));
    crate::ui::wire_zoom(&window, {
        let clock = clock.clone();
        move || clock.get()
    });
    let ann = ConversationId::contact("ann");
    let mut chat = ChatState::default();
    chat.apply(Event::Linked {
        account: "me".into(),
        service_id: "me".into(),
    });
    chat.apply(Event::Synced);
    chat.apply(Event::Conversations(vec![Conversation {
        id: ann.clone(),
        title: "Ann".into(),
        settings: ChatSettings {
            accepted: true,
            ..ChatSettings::default()
        },
        ..Conversation::default()
    }]));
    chat.select(&ann);
    let now = b33p_core::now_millis();
    let photo = |id: &str, timestamp| ChatMessage {
        conversation: ann.clone(),
        sender_id: "ann".into(),
        sender: "Ann".into(),
        timestamp,
        attachments: vec![{
            let mut photo =
                Attachment::without_pointer(AttachmentId(id.into()), AttachmentKind::Image);
            (photo.width, photo.height) = (2000, 1000);
            photo
        }],
        ..ChatMessage::default()
    };
    chat.apply(Event::History {
        conversation: ann.clone(),
        messages: vec![photo("first", now - 2000), photo("second", now - 1000)],
        reactions: Vec::new(),
        older: None,
    });
    for id in ["first", "second"] {
        chat.apply(Event::Attachment {
            id: AttachmentId(id.into()),
            content: Ok(AttachmentContent::Picture(std::sync::Arc::new(Picture {
                width: 20,
                height: 10,
                rgba: vec![128; 20 * 10 * 4],
            }))),
        });
    }
    let images = Rc::new(crate::Images::default());
    crate::ui::render(
        &window,
        &chat,
        &images,
        Update {
            screen: true,
            ..Update::reset()
        },
        true,
    );
    let chat = Rc::new(RefCell::new(chat));
    let sent = Rc::new(RefCell::new(Vec::new()));
    // As `Shared::act` does: the command goes out, the window is drawn again.
    let act = {
        let window = window.as_weak();
        let (chat, sent) = (chat.clone(), sent.clone());
        move |action: &dyn Fn(&mut ChatState) -> Option<b33p_core::Command>| {
            let command = action(&mut chat.borrow_mut());
            sent.borrow_mut().extend(command);
            if let Some(window) = window.upgrade() {
                crate::ui::render(&window, &chat.borrow(), &images, Update::default(), false);
            }
        }
    };
    window.global::<OpenChat>().on_open_attachment({
        let act = act.clone();
        move |id| act(&|chat| crate::ui::open_picture(chat, &id))
    });
    window.global::<Viewer>().on_step({
        let act = act.clone();
        move |by| act(&|chat| chat.step_viewer(by))
    });
    window.global::<Viewer>().on_close(move || {
        act(&|chat| {
            chat.close_viewer();
            None
        })
    });
    window.show().unwrap();
    settle(&window);
    (window, chat, sent, clock)
}

/// A click on a photo in the chat opens it over the window, asks for it at full size and
/// says whose it is; ←/→ go through the chat's photos, and Esc closes it.
#[test]
fn a_photo_opens_in_the_viewer_and_arrows_go_through_the_chat() {
    use slint::platform::{Key, WindowEvent};
    let (window, chat, sent, _clock) = window_with_photos();
    let viewer = window.global::<Viewer>();
    assert!(!viewer.get_open());
    ElementHandle::find_by_accessible_label(&window, "Open picture")
        .next()
        .expect("the photo can be clicked")
        .mock_single_click(PointerEventButton::Left);
    settle(&window);
    assert!(viewer.get_open());
    assert!(matches!(
        sent.borrow().as_slice(),
        [b33p_core::Command::FetchFullPicture(a)] if a.id.0 == "first"
    ));
    assert_eq!((viewer.get_index(), viewer.get_count()), (0, 2));
    let label = format!("Photo from Ann, {}", viewer.get_time());
    assert!(
        find(&window, &label).is_some(),
        "the overlay says what it shows"
    );
    assert!(find(&window, "Save to Downloads").is_some());
    assert!(find(&window, "Open with another app").is_some());
    assert!(
        find(&window, "Previous picture").is_none(),
        "nothing before the first"
    );

    let key = |key: Key| {
        let text = SharedString::from(char::from(key));
        window
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text });
        settle(&window);
    };
    key(Key::RightArrow);
    assert_eq!(viewer.get_index(), 1);
    assert_eq!(viewer.get_key(), "second");
    assert!(
        find(&window, "Next picture").is_none(),
        "nothing after the last"
    );
    key(Key::RightArrow);
    assert_eq!(viewer.get_index(), 1, "the last stays");
    key(Key::LeftArrow);
    assert_eq!(viewer.get_index(), 0);

    key(Key::Escape);
    assert!(!viewer.get_open());
    assert!(chat.borrow().viewer().is_none());
}

/// The wheel zooms in from fitting the window and catches at 100%: the notch right after
/// stays there, as in a fast spin, and one a moment later goes on. A double click on the
/// picture goes back to fitting it.
#[test]
fn the_wheel_catches_at_actual_size() {
    use slint::platform::WindowEvent;
    let (window, _chat, _sent, clock) = window_with_photos();
    let viewer = window.global::<Viewer>();
    find(&window, "Open picture")
        .expect("the photo can be clicked")
        .mock_single_click(PointerEventButton::Left);
    settle(&window);
    let backdrop = ElementHandle::find_by_element_id(&window, "PictureViewer::touch")
        .next()
        .expect("the viewer is open");
    let fit = viewer.get_fit_zoom();
    assert!(fit < 0.5, "a 2000 px picture fits 800 px at {fit}");
    assert_eq!(viewer.get_zoom(), 0.0, "it opens fitted");
    let notch = viewer.get_notch();
    let mut zooms = Vec::new();
    while viewer.get_zoom() < 1.0 {
        // A notch a second, slower than a spin.
        clock.set(clock.get() + std::time::Duration::from_secs(1));
        backdrop.scroll(0., notch);
        settle(&window);
        zooms.push(viewer.get_zoom());
        assert!(zooms.len() < 40, "never got to 100%: {zooms:?}");
    }
    assert_eq!(
        viewer.get_zoom(),
        1.0,
        "caught at 100%, not past it: {zooms:?}"
    );
    assert!(zooms.windows(2).all(|w| w[0] < w[1]), "{zooms:?}");
    assert!(find(&window, "100%").is_some() || viewer.get_shown_zoom() == 1.0);
    // The rest of a fast spin.
    clock.set(clock.get() + std::time::Duration::from_millis(50));
    backdrop.scroll(0., notch);
    settle(&window);
    assert_eq!(viewer.get_zoom(), 1.0, "held for a moment");
    clock.set(clock.get() + std::time::Duration::from_millis(100));
    backdrop.scroll(0., notch);
    settle(&window);
    assert!(viewer.get_zoom() > 1.0, "and then goes on");

    // Twice on the picture, in the middle of the window.
    let middle = slint::LogicalPosition::new(400., 250.);
    for _ in 0..2 {
        window.window().dispatch_event(WindowEvent::PointerPressed {
            position: middle,
            button: PointerEventButton::Left,
        });
        window
            .window()
            .dispatch_event(WindowEvent::PointerReleased {
                position: middle,
                button: PointerEventButton::Left,
            });
    }
    settle(&window);
    assert!(viewer.get_open(), "a click on the picture doesn't close it");
    assert_eq!(
        viewer.get_zoom(),
        1.0,
        "a double click from anything but 100% goes there"
    );
    for _ in 0..2 {
        window.window().dispatch_event(WindowEvent::PointerPressed {
            position: middle,
            button: PointerEventButton::Left,
        });
        window
            .window()
            .dispatch_event(WindowEvent::PointerReleased {
                position: middle,
                button: PointerEventButton::Left,
            });
    }
    settle(&window);
    assert_eq!(viewer.get_zoom(), 0.0, "and from 100% back to fitting");
}

/// A click beside the picture closes the viewer.
#[test]
fn a_click_beside_the_picture_closes_the_viewer() {
    let (window, _chat, _sent, _clock) = window_with_photos();
    let viewer = window.global::<Viewer>();
    find(&window, "Open picture")
        .expect("the photo can be clicked")
        .mock_single_click(PointerEventButton::Left);
    settle(&window);
    assert!(viewer.get_open());
    let corner = slint::LogicalPosition::new(30., 480.);
    window
        .window()
        .dispatch_event(slint::platform::WindowEvent::PointerPressed {
            position: corner,
            button: PointerEventButton::Left,
        });
    window
        .window()
        .dispatch_event(slint::platform::WindowEvent::PointerReleased {
            position: corner,
            button: PointerEventButton::Left,
        });
    settle(&window);
    assert!(!viewer.get_open());
}

/// No part of a message makes its row wider than the chat: the list would get a sideways
/// scroll bar, drawn over the newest message.
#[test]
fn no_message_is_wider_than_the_chat() {
    use crate::generated::{AttachmentItem, ReactionItem};
    use crate::markdown::breakable_text;
    // A word longer than any bubble is wide: an address, a hash.
    let long = "x".repeat(200);
    let attachment = |item: AttachmentItem| ModelRc::new(VecModel::from(vec![item]));
    let cases = [
        ("a long word", message(&long)),
        (
            "a long sender's name",
            MessageItem {
                show_sender: true,
                sender: long.clone().into(),
                ..message("hi")
            },
        ),
        (
            "a quote's long author",
            MessageItem {
                quote_author: long.clone().into(),
                quote_text: long.clone().into(),
                ..message("hi")
            },
        ),
        (
            "a link preview's long title",
            MessageItem {
                preview_url: "https://example.org".into(),
                preview_title: breakable_text(&long).into(),
                preview_description: long.clone().into(),
                preview_site: long.clone().into(),
                ..message("hi")
            },
        ),
        (
            "a picture's long caption",
            MessageItem {
                attachments: attachment(AttachmentItem {
                    id: "1".into(),
                    inline: true,
                    width: 280.0,
                    height: 200.0,
                    caption: breakable_text(&long).into(),
                    ..Default::default()
                }),
                ..message("hi")
            },
        ),
        (
            "a file's long name",
            MessageItem {
                attachments: attachment(AttachmentItem {
                    id: "1".into(),
                    label: long.clone().into(),
                    status: long.clone().into(),
                    can_save: true,
                    ..Default::default()
                }),
                ..message("hi")
            },
        ),
        (
            "reactions and readers",
            MessageItem {
                outgoing: true,
                delivery: DeliveryState::Read,
                reactions: ModelRc::new(VecModel::from(
                    (0..8)
                        .map(|_| ReactionItem {
                            emoji: "👍".into(),
                            count: 12,
                            mine: false,
                        })
                        .collect::<Vec<_>>(),
                )),
                readers: ModelRc::new(VecModel::from(
                    (0..3)
                        .map(|_| ReaderItem {
                            name: "N".into(),
                            initials: "N".into(),
                            ..Default::default()
                        })
                        .collect::<Vec<_>>(),
                )),
                more_readers: 5,
                ..message("hi")
            },
        ),
    ];
    let (window, messages) = window_with_messages(0);
    for (case, item) in cases {
        messages.set_vec(vec![item]);
        settle(&window);
        let list = ElementHandle::find_by_element_id(&window, "AppWindow::message-list")
            .next()
            .expect("a chat is open");
        let edge = list.absolute_position().x + list.size().width;
        let widest = list.visit_descendants(|element| {
            let right = element.absolute_position().x + element.size().width;
            if right > edge + 0.5 {
                std::ops::ControlFlow::Break(right - edge)
            } else {
                std::ops::ControlFlow::Continue(())
            }
        });
        assert_eq!(widest, None, "{case} reaches past the chat's edge");
    }
}

/// When a row is too wide after all, the list's sideways scroll bar (Fluent's is 14px tall,
/// drawn over the list's bottom edge) leaves the newest message uncovered.
#[test]
fn the_sideways_scroll_bar_leaves_the_newest_message_clear() {
    let (window, messages) = window_with_messages(30);
    let list = || {
        ElementHandle::find_by_element_id(&window, "AppWindow::message-list")
            .next()
            .expect("a chat is open")
    };
    let gap_below_newest = || {
        let list = list();
        let bottom = list.absolute_position().y + list.size().height;
        let newest = ElementHandle::find_by_element_id(&window, "Bubble::bubble")
            .map(|bubble| bubble.absolute_position().y + bubble.size().height)
            .fold(f32::MIN, f32::max);
        bottom - newest
    };
    let without_bar = gap_below_newest();
    assert!(
        without_bar < 14.0,
        "no room is kept while there is no bar: {without_bar}"
    );
    // Nothing a sender sends is this wide (see `no_message_is_wider_than_the_chat`): a day
    // heading is, as a stand-in.
    messages.set_row_data(
        29,
        MessageItem {
            day: "x".repeat(200).into(),
            ..message("Message 29")
        },
    );
    settle(&window);
    assert!(
        gap_below_newest() >= 14.0,
        "the newest message ends {}px above the list's bottom edge",
        gap_below_newest()
    );
}

/// A message of one line, long or short, leaves the list as wide as the chat. (Its text is
/// also measured on one line, out of sight, to see whether the time fits beside it; that
/// measure once counted towards the row's width, and the list scrolled sideways into empty
/// space.) The list being wider shows in the room kept under the newest message for the
/// scroll bar; see `the_sideways_scroll_bar_leaves_the_newest_message_clear`.
#[test]
fn a_message_of_one_line_doesnt_widen_the_list() {
    let (window, messages) = window_with_messages(30);
    let room_below_newest = || {
        let list = ElementHandle::find_by_element_id(&window, "AppWindow::message-list")
            .next()
            .expect("a chat is open");
        let bottom = list.absolute_position().y + list.size().height;
        let newest = ElementHandle::find_by_element_id(&window, "Bubble::bubble")
            .map(|bubble| bubble.absolute_position().y + bubble.size().height)
            .fold(f32::MIN, f32::max);
        bottom - newest
    };
    // Up to the longest that is measured so (119 characters).
    let sentence =
        "An ordinary message, sent to see what the list does with it, as long as it gets. ";
    for length in [20, 60, 90, 119] {
        let text: String = sentence.chars().cycle().take(length).collect();
        messages.set_row_data(
            29,
            MessageItem {
                outgoing: true,
                delivery: DeliveryState::Read,
                ..message(&text)
            },
        );
        settle(&window);
        assert!(
            room_below_newest() < 14.0,
            "{length} characters make the list scroll sideways"
        );
    }
}
