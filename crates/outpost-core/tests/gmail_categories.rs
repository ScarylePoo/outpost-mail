//! Gmail's inbox categories, against a real Dovecot made to look like Gmail
//! (`GmailFront`). What this cannot show is that Gmail itself answers the
//! search the way its documentation says.

mod common;

use common::{message, GmailFront, TempDir, TestServer, PASSWORD};
use outpost_core::accounts::MemorySecrets;
use outpost_core::api::{CategoryInfo, Command, Event, FolderInfo, Response, Secret, SyncState};
use outpost_core::{Config, Core};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn wait_for<T>(events: &Receiver<Event>, what: &str, mut wanted: impl FnMut(&Event) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(event) => {
                if let Some(found) = wanted(&event) {
                    return found;
                }
            }
            Err(_) => panic!("timed out waiting for {what}"),
        }
    }
}

fn inbox(core: &Core) -> FolderInfo {
    match core.handle(Command::ListFolders).unwrap() {
        Response::Folders { folders } => folders.into_iter().find(|f| f.role.as_deref() == Some("inbox")).unwrap(),
        other => panic!("{other:?}"),
    }
}

fn subjects(core: &Core, folder: &str, category: Option<&str>, conversations: bool) -> Vec<String> {
    let category = category.map(String::from);
    match core.handle(Command::ListMessages { folder: folder.into(), offset: 0, limit: 100, conversations, category }).unwrap() {
        Response::Messages { rows, total, .. } => {
            assert_eq!(total as usize, rows.len());
            rows.into_iter().map(|r| r.subject).collect()
        }
        other => panic!("{other:?}"),
    }
}

/// A message Gmail would have put in `category`.
fn sorted(n: u32, subject: &str, category: &str) -> Vec<u8> {
    [format!("X-Test-Category: {category}\r\n").as_bytes(), &message(n, subject, "body")].concat()
}

fn counts(info: &FolderInfo) -> Vec<(&str, u32, u32)> {
    info.categories.iter().map(|c: &CategoryInfo| (c.name.as_str(), c.total, c.unread)).collect()
}

#[test]
fn a_gmail_inbox_is_shown_by_category() {
    let Some(server) = TestServer::start() else { return };
    let mut other = server.other_client("gail");
    other.append("INBOX", "", &message(1, "from a person", "body"));
    other.append("INBOX", "\\Seen", &message(2, "from another", "body"));
    other.append("INBOX", "", &sorted(3, "half price", "promotions"));
    other.append("INBOX", "\\Seen", &sorted(4, "last chance", "promotions"));
    other.append("INBOX", "", &sorted(5, "your parcel", "updates"));
    // Categories are the inbox's. The same kind of mail elsewhere is not sorted.
    other.append("Sent", "\\Seen", &sorted(6, "filed already", "promotions"));

    let front = GmailFront::start(server.port);
    let data = TempDir::new();
    let (tx, events) = mpsc::channel();
    let config = Config { data_dir: Some(data.path().to_path_buf()), downloads_dir: None };
    let core = Core::start_with_secrets(config, Arc::new(MemorySecrets::default()), move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    core.handle(Command::AddAccount {
        host: "127.0.0.1".into(),
        port: front.port,
        encrypted: false,
        username: "gail".into(),
        password: Secret(PASSWORD.into()),
        remember: true,
        sending: None,
    })
    .unwrap();
    wait_for(&events, "the account to be up to date", |e| match e {
        Event::AccountStatus { status, .. } if status.state == SyncState::UpToDate => Some(()),
        _ => None,
    });

    // The folder says what categories it has, "primary" being the rest.
    let info = inbox(&core);
    assert_eq!((info.total, info.unread), (5, 3));
    assert_eq!(
        counts(&info),
        [("primary", 2, 1), ("promotions", 2, 1), ("social", 0, 0), ("updates", 1, 1), ("forums", 0, 0)]
    );
    let folder = info.id.clone();

    // The list can be asked for one category, as messages or conversations.
    for conversations in [false, true] {
        assert_eq!(subjects(&core, &folder, None, conversations).len(), 5);
        assert_eq!(subjects(&core, &folder, Some("promotions"), conversations), ["last chance", "half price"]);
        assert_eq!(subjects(&core, &folder, Some("updates"), conversations), ["your parcel"]);
        assert_eq!(subjects(&core, &folder, Some("primary"), conversations), ["from another", "from a person"]);
        assert!(subjects(&core, &folder, Some("social"), conversations).is_empty());

        // So can its layout, and a message's place in it.
        let Response::FolderLayout { total, preview_lens, .. } = core
            .handle(Command::FolderLayout { folder: folder.clone(), conversations, category: Some("promotions".into()) })
            .unwrap()
        else {
            panic!()
        };
        assert_eq!((total, preview_lens.len()), (2, 2));
        let Response::Messages { rows, .. } = core
            .handle(Command::ListMessages { folder: folder.clone(), offset: 0, limit: 100, conversations, category: None })
            .unwrap()
        else {
            panic!()
        };
        let id = |subject: &str| rows.iter().find(|r| r.subject == subject).unwrap().id;
        let place = |subject: &str, category: Option<&str>| {
            let category = category.map(String::from);
            match core.handle(Command::LocateMessage { folder: folder.clone(), id: id(subject), conversations, category }).unwrap() {
                Response::Located { index } => index,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(place("half price", None), Some(2));
        assert_eq!(place("half price", Some("promotions")), Some(1));
        assert_eq!(place("half price", Some("primary")), None);
        assert_eq!(place("from a person", Some("primary")), Some(1));
    }

    // The sent folder has none.
    let Response::Folders { folders } = core.handle(Command::ListFolders).unwrap() else { panic!() };
    assert!(folders.iter().filter(|f| f.role.as_deref() != Some("inbox")).all(|f| f.categories.is_empty()));

    // New mail is sorted as it arrives, and mail that leaves stops counting.
    other.append("INBOX", "", &sorted(7, "someone liked your post", "social"));
    let deadline = Instant::now() + Duration::from_secs(30);
    while subjects(&core, &folder, Some("social"), false) != ["someone liked your post"] {
        assert!(Instant::now() < deadline, "the new message was never sorted");
        std::thread::sleep(Duration::from_millis(100));
    }
    let Response::Messages { rows, .. } = core
        .handle(Command::ListMessages { folder: folder.clone(), offset: 0, limit: 100, conversations: false, category: Some("promotions".into()) })
        .unwrap()
    else {
        panic!()
    };
    core.handle(Command::DeleteMessages { folder: folder.clone(), ids: vec![rows[0].id], permanently: false }).unwrap();
    let info = inbox(&core);
    assert_eq!(
        counts(&info),
        [("primary", 2, 1), ("promotions", 1, 1), ("social", 1, 1), ("updates", 1, 1), ("forums", 0, 0)]
    );
    let Response::Folders { folders } = core.handle(Command::ListFolders).unwrap() else { panic!() };
    assert!(folders.iter().find(|f| f.role.as_deref() == Some("trash")).unwrap().categories.is_empty());
}

#[test]
fn an_ordinary_server_has_no_categories() {
    let Some(server) = TestServer::start() else { return };
    let mut other = server.other_client("omar");
    other.append("INBOX", "", &sorted(1, "half price", "promotions"));
    let data = TempDir::new();
    let (tx, events) = mpsc::channel();
    let config = Config { data_dir: Some(data.path().to_path_buf()), downloads_dir: None };
    let core = Core::start_with_secrets(config, Arc::new(MemorySecrets::default()), move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    core.handle(Command::AddAccount {
        host: "127.0.0.1".into(),
        port: server.port,
        encrypted: false,
        username: "omar".into(),
        password: Secret(PASSWORD.into()),
        remember: true,
        sending: None,
    })
    .unwrap();
    wait_for(&events, "the account to be up to date", |e| match e {
        Event::AccountStatus { status, .. } if status.state == SyncState::UpToDate => Some(()),
        _ => None,
    });
    let info = inbox(&core);
    assert_eq!(info.total, 1);
    assert!(info.categories.is_empty());
    assert_eq!(subjects(&core, &info.id, Some("primary"), false), ["half price"]);
}

/// Gmail files what is sent through it in Sent by itself. Outpost uploads
/// no copy of its own, and must fetch Gmail's at once rather than at the
/// next full pass, or the message just sent is nowhere to be seen.
#[test]
fn mail_sent_through_gmail_is_in_sent_straight_away() {
    use common::smtp::SmtpSink;
    use outpost_core::api::{DraftContent, SendingSettings};

    let Some(server) = TestServer::start() else { return };
    let sink = SmtpSink::start();
    let mut other = server.other_client("gus");
    other.append("INBOX", "", &message(1, "hello", "body"));
    let front = GmailFront::start(server.port);
    let data = TempDir::new();
    let (tx, events) = mpsc::channel();
    let config = Config { data_dir: Some(data.path().to_path_buf()), downloads_dir: None };
    let core = Core::start_with_secrets(config, Arc::new(MemorySecrets::default()), move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    core.handle(Command::AddAccount {
        host: "127.0.0.1".into(),
        port: front.port,
        encrypted: false,
        username: "gus".into(),
        password: Secret(PASSWORD.into()),
        remember: true,
        sending: Some(SendingSettings {
            name: "Gus".into(),
            address: "gus@example.com".into(),
            host: "127.0.0.1".into(),
            port: sink.port,
            security: "plaintext".into(),
        }),
    })
    .unwrap();
    wait_for(&events, "the account to be up to date", |e| match e {
        Event::AccountStatus { status, .. } if status.state == SyncState::UpToDate => Some(()),
        _ => None,
    });
    let Response::Folders { folders } = core.handle(Command::ListFolders).unwrap() else { panic!() };
    let sent = folders.iter().find(|f| f.role.as_deref() == Some("sent")).unwrap().id.clone();

    let draft = DraftContent { to: "ann@example.com".into(), subject: "on my way".into(), body: "See you at six.\n".into(), ..DraftContent::default() };
    core.handle(Command::SendMessage { account: "acct/gus".into(), draft, delay_seconds: 0 }).unwrap();

    // The test plays Gmail's part: a moment after the message is handed
    // over, a copy of it appears in the sender's Sent folder.
    let deadline = Instant::now() + Duration::from_secs(15);
    while sink.messages().is_empty() {
        assert!(Instant::now() < deadline, "the message was never handed to the outgoing server");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(other.subjects_in("Sent").is_empty(), "Outpost uploaded no copy of its own");
    std::thread::sleep(Duration::from_millis(1500));
    other.append("Sent", "\\Seen", &sink.messages()[0].message);

    // Seconds, where the next full pass would have been ten minutes away.
    let deadline = Instant::now() + Duration::from_secs(10);
    while subjects(&core, &sent, None, false) != ["on my way"] {
        assert!(Instant::now() < deadline, "the sent message did not appear in Sent");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(other.subjects_in("Sent").len(), 1, "and there is one copy on the server, not two");
}
