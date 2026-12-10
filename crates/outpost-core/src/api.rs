//! The wire types of the command-and-event interface.
//!
//! Everything the interface can ask of the core is a [`Command`]; every answer
//! is a [`Response`] or a [`CoreError`]; everything the core says unprompted is
//! an [`Event`]. All of them serialise to JSON with a `type` tag and camelCase
//! fields. `ui/src/core/api.ts` mirrors these types by hand and
//! `tests/wire_format.rs` pins the JSON shape, so a change here that the
//! interface would not understand fails a test.
//!
//! Nothing in this module may depend on a shell (Tauri, Electron).

use serde::{Deserialize, Serialize};

/// Identifies a folder. Opaque to the interface.
pub type FolderId = String;

/// The largest page `ListMessages` will return. Larger requests are clamped.
pub const MAX_PAGE: u32 = 1000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Command {
    /// Liveness and version check.
    Ping,
    /// The folder tree, flattened, in display order.
    ListFolders,
    /// What the list needs to lay out a whole folder without loading it:
    /// the row count and each row's preview length in characters.
    /// With `conversations`, a row is a conversation rather than a message.
    FolderLayout {
        folder: FolderId,
        #[serde(default)]
        conversations: bool,
        /// Only this category of the folder (`FolderInfo::categories`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<String>,
    },
    /// One page of rows, in the folder's sort order.
    ListMessages {
        folder: FolderId,
        offset: u32,
        limit: u32,
        /// One row per conversation: its newest message in the folder.
        #[serde(default)]
        conversations: bool,
        /// Only this category of the folder (`FolderInfo::categories`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<String>,
    },
    /// A message, prepared for reading. `folder` is any folder of the
    /// message's account.
    OpenMessage { folder: FolderId, id: i64 },
    /// Checks a message's signatures again on this computer, which means
    /// looking up the signers' keys. May take a few seconds.
    RecheckSignature { folder: FolderId, id: i64 },
    /// The whole conversation a message belongs to, across folders, each
    /// message reduced to what its sender wrote.
    OpenThread { folder: FolderId, id: i64 },
    /// Full-text search, newest first. Every word must match; the last word
    /// matches as a prefix unless the text ends with a space.
    Search {
        /// What to search: an account's id for all of its mail, or a
        /// folder's id for that folder alone.
        scope: FolderId,
        text: String,
        limit: u32,
    },
    /// Marks messages read or unread, flagged or not. `None` leaves that
    /// mark as it is. Shown at once; the server is told in the background.
    /// `folder` is any folder of the messages' account.
    ChangeFlags {
        folder: FolderId,
        ids: Vec<i64>,
        seen: Option<bool>,
        flagged: Option<bool>,
    },
    /// Gives messages a subject of the user's own, shown in place of the
    /// sender's; `None` (or an empty one) restores the sender's. The
    /// messages themselves are not changed, here or on the server.
    /// `folder` is any folder of the messages' account.
    RenameSubject {
        folder: FolderId,
        ids: Vec<i64>,
        subject: Option<String>,
    },
    /// Moves messages to another folder of the same account.
    MoveMessages { ids: Vec<i64>, to: FolderId },
    /// Moves messages to the account's archive folder.
    ArchiveMessages { folder: FolderId, ids: Vec<i64> },
    /// Deletes messages. Normally that moves them to the trash folder, and
    /// the answer says where they were.
    /// With `permanently`, they are removed for good: the interface asks
    /// the user before sending that.
    DeleteMessages {
        folder: FolderId,
        ids: Vec<i64>,
        permanently: bool,
    },
    /// Creates a folder. `parent` is the folder to create it in, or an
    /// account's id for the top level.
    CreateFolder { parent: FolderId, name: String },
    /// Deletes a folder and the mail in it. The interface asks first.
    DeleteFolder { folder: FolderId },
    /// Writes one of a message's attachments to the downloads folder,
    /// under a name that does not replace anything there.
    SaveAttachment { folder: FolderId, id: i64, index: u32 },
    /// Where a message now is in a folder's list, so the list can keep its
    /// place when the folder changes underneath it.
    LocateMessage {
        folder: FolderId,
        id: i64,
        /// Locate the message's conversation in the conversation list.
        #[serde(default)]
        conversations: bool,
        /// Only this category of the folder (`FolderInfo::categories`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<String>,
    },
    /// The accounts and what each one's sync is doing.
    ListAccounts,
    /// Signs in to check the details, then adds the account and starts
    /// syncing it. Answers `Accepted` at once; the outcome arrives as an
    /// `AccountAdded` or `AccountSetupFailed` event.
    AddAccount {
        host: String,
        port: u16,
        /// False only when the user has explicitly chosen an unencrypted
        /// connection for this account.
        encrypted: bool,
        username: String,
        password: Secret,
        /// Keep the password in the operating system's credential store.
        remember: bool,
        /// How to send mail from the account. Can be left out and set later.
        #[serde(default)]
        sending: Option<SendingSettings>,
    },
    /// Sets or changes how an account sends mail.
    SetSending { account: FolderId, sending: SendingSettings },
    // ---- calendars, tasks and contacts (phase two) ------------------------
    /// The calendar-and-contacts accounts, with their calendars, task lists
    /// and address books.
    ListDavAccounts,
    /// Signs in to a CalDAV/CardDAV server to check the details, then adds
    /// the account and starts syncing it. Answers `Accepted` at once; the
    /// outcome arrives as `DavAccountAdded` or `DavAccountSetupFailed`.
    /// `url` is the server's address; `https://` is assumed unless it says
    /// `http://`.
    AddDavAccount {
        url: String,
        username: String,
        password: Secret,
        remember: bool,
    },
    /// Supplies the password for an account that has none stored, or whose
    /// stored one was refused.
    ProvideDavPassword {
        account: FolderId,
        password: Secret,
        remember: bool,
    },
    /// Removes a calendar-and-contacts account from this computer. Nothing
    /// changes on the server. `password` is the settings password.
    RemoveDavAccount {
        account: FolderId,
        #[serde(default)]
        password: Option<Secret>,
    },
    /// Whether a calendar, task list or address book is synced and shown,
    /// and in which colour (`None` is the server's own).
    SetDavCollection {
        account: FolderId,
        collection: i64,
        enabled: bool,
        color: Option<String>,
    },
    /// Syncs an account now.
    SyncDav { account: FolderId },
    /// Every occurrence of every event between two times (unix seconds), in
    /// every account, earliest first.
    ListEvents { from: i64, to: i64 },
    ListTasks,
    /// Contacts matching every word of `query` (all of them if it is
    /// empty), by name.
    ListContacts { query: String, limit: u32 },
    /// One event, task or contact in full.
    OpenDavItem { account: FolderId, id: i64 },
    /// Saves a new event (`id` is `None`) or changes one. It shows at once
    /// and is sent to the server in the background.
    SaveEvent {
        account: FolderId,
        collection: i64,
        id: Option<i64>,
        event: EventContent,
    },
    SaveTask {
        account: FolderId,
        collection: i64,
        id: Option<i64>,
        task: TaskContent,
    },
    SaveContact {
        account: FolderId,
        collection: i64,
        id: Option<i64>,
        contact: ContactContent,
    },
    /// Answers the meeting invitation a message carries: `accepted`,
    /// `tentative` or `declined`. Unless declined, the event goes into the
    /// given calendar (replacing an earlier copy of the same event); the
    /// answer is mailed to the organiser from the message's own account.
    /// `remove` takes a cancelled event out of the calendar and mails
    /// nothing.
    AnswerInvitation {
        folder: FolderId,
        id: i64,
        answer: String,
        account: FolderId,
        collection: i64,
    },
    /// Deletes an event, task or contact. The interface asks first.
    DeleteDavItem { account: FolderId, id: i64 },
    /// The general settings.
    GetGeneral,
    /// Changes the general settings. `password` is needed if one is set.
    SetGeneral {
        general: crate::settings::General,
        #[serde(default)]
        password: Option<Secret>,
    },
    /// What is known about a newer version. With `force`, or if the last
    /// answer is more than a day old and checking is switched on, GitHub is
    /// asked and [`Event::UpdateChecked`] follows.
    CheckForUpdate {
        #[serde(default)]
        force: bool,
    },
    /// How the app looks.
    GetAppearance,
    /// Changes how the app looks. Never needs the settings password.
    SetAppearance { appearance: crate::settings::Appearance },
    /// Changes where an account's mail is fetched from, and its signature.
    /// The user name cannot be changed: that would be a different mailbox.
    /// `password` is the settings password, needed if one is set.
    UpdateAccount {
        account: FolderId,
        host: String,
        port: u16,
        encrypted: bool,
        signature: String,
        #[serde(default)]
        password: Option<Secret>,
    },
    /// Removes an account from this computer: its settings, its stored
    /// password and its downloaded mail. Nothing is changed on the server.
    /// The interface asks the user first.
    RemoveAccount {
        account: FolderId,
        #[serde(default)]
        password: Option<Secret>,
    },
    /// Writes a message out as a standard mail file (`.eml`), exactly as it
    /// was received: to `to`, the file the user chose, or without one to
    /// the downloads folder under the message's subject.
    ExportMessage {
        folder: FolderId,
        id: i64,
        #[serde(default)]
        to: Option<String>,
    },
    /// The protection settings.
    GetProtection,
    /// Changes the protection settings. `password` is needed if one is set.
    SetProtection {
        protection: crate::settings::Protection,
        #[serde(default)]
        password: Option<Secret>,
    },
    /// Sets, changes or (with no `new`) removes the password that guards
    /// the protection settings and the overriding of warnings.
    SetProtectionPassword {
        #[serde(default)]
        current: Option<Secret>,
        #[serde(default)]
        new: Option<Secret>,
    },
    /// Trusts a message despite its failed sender checks (its links and
    /// attachments work again), or withdraws that. `password` is needed if
    /// one is set.
    TrustMessage {
        folder: FolderId,
        id: i64,
        trusted: bool,
        #[serde(default)]
        password: Option<Secret>,
    },
    /// Confirms or changes which server's sender checks are believed for
    /// an account. An empty name means none: every message then shows as
    /// not checked.
    /// `password` is the settings password, needed if one is set.
    SetCheckingServer {
        account: FolderId,
        server: String,
        #[serde(default)]
        password: Option<Secret>,
    },
    /// The starting point for a reply to, or a forward of, a message.
    /// `mode` is `reply`, `replyAll` or `forward`.
    ComposeReply { folder: FolderId, id: i64, mode: String },
    /// A stored draft (or a message left in the outbox), for editing.
    EditDraft { folder: FolderId, id: i64 },
    /// Saves what the composer holds as a draft, here and on the server.
    SaveDraft { account: FolderId, draft: DraftContent },
    /// Puts a message in the outbox. It is sent after `delay_seconds`,
    /// during which `CancelSend` takes it back.
    SendMessage {
        account: FolderId,
        draft: DraftContent,
        delay_seconds: u32,
    },
    /// Takes a message back out of the outbox and makes it a draft again.
    CancelSend { account: FolderId, id: i64 },
    /// Supplies the password for an account that has none stored, or whose
    /// stored one was refused, and starts syncing it.
    ProvidePassword {
        account: FolderId,
        password: Secret,
        remember: bool,
    },
    /// Checks every folder of an account now instead of at the next poll.
    SyncNow { account: FolderId },
}

/// A password in transit between the interface and the core. It prints as
/// `***` so that it cannot end up in a log by way of a debug message.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Response {
    Pong {
        core_version: String,
    },
    Folders {
        folders: Vec<FolderInfo>,
    },
    FolderLayout {
        folder: FolderId,
        total: u32,
        preview_lens: Vec<u16>,
    },
    Messages {
        folder: FolderId,
        offset: u32,
        total: u32,
        rows: Vec<MessageRow>,
    },
    SearchResults {
        rows: Vec<MessageRow>,
    },
    Message {
        message: MessageView,
    },
    Thread {
        thread: ThreadView,
    },
    DavAccounts {
        accounts: Vec<DavAccountInfo>,
    },
    Events {
        events: Vec<EventRow>,
    },
    Tasks {
        tasks: Vec<TaskRow>,
    },
    Contacts {
        contacts: Vec<ContactRow>,
    },
    DavItem {
        item: DavItemView,
    },
    /// The item was saved here; `id` is its id.
    DavSaved {
        id: i64,
    },
    General {
        general: crate::settings::General,
    },
    Appearance {
        appearance: crate::settings::Appearance,
    },
    Update {
        /// A version newer than this one, as far as is known.
        newer: Option<crate::updates::Newer>,
        /// GitHub has been asked at least once.
        checked: bool,
        /// It is being asked now; an event follows.
        checking: bool,
    },
    Protection {
        protection: crate::settings::Protection,
        /// A password is needed to change these or to override a warning.
        password_set: bool,
    },
    /// One entry per signature on the message; empty if it has none.
    SignatureRechecked {
        signatures: Vec<SignatureLine>,
        /// Outpost's own check vouches for the sender: a valid signature by
        /// the From domain, on a message the server did not fail. Earns
        /// the green check even where the server recorded nothing.
        verified: bool,
    },
    AttachmentSaved {
        /// Where it was written.
        path: String,
        /// The file name it was given.
        name: String,
    },
    Draft {
        draft: DraftContent,
    },
    DraftSaved {
        id: i64,
    },
    SendQueued {
        /// The message's row in the outbox.
        id: i64,
    },
    SendCancelled {
        /// False if the message had already gone.
        cancelled: bool,
    },
    FolderCreated {
        folder: FolderId,
    },
    Located {
        /// `None` if the message is no longer in the folder.
        index: Option<u32>,
    },
    Accounts {
        accounts: Vec<AccountInfo>,
    },
    /// Messages were deleted. `from` says where the ones that went to the
    /// trash had been, so that moving them back there undoes it. Empty when
    /// they were removed for good.
    Deleted {
        from: Vec<DeletedFrom>,
    },
    /// The command was accepted; results arrive as events.
    Accepted,
}

/// Messages that were deleted from one folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletedFrom {
    pub folder: FolderId,
    pub ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Event {
    /// What an account's sync is doing changed.
    AccountStatus {
        account: FolderId,
        status: SyncStatus,
    },
    /// The contents of a folder changed: messages arrived, left, were
    /// re-flagged or gained their body.
    FolderChanged { folder: FolderId },
    /// An account's set of folders changed.
    FoldersChanged { account: FolderId },
    /// Something the user should be told, once: an action the server
    /// refused, for example.
    Notice { account: FolderId, text: String },
    /// `AddAccount` succeeded.
    AccountAdded { account: FolderId },
    /// An account was removed from this computer.
    AccountRemoved { account: FolderId },
    /// `AddDavAccount` succeeded.
    DavAccountAdded { account: FolderId },
    /// `AddDavAccount` failed. Nothing was saved.
    DavAccountSetupFailed { error: String },
    /// Calendars, tasks or contacts changed: an account was added or
    /// removed, its sync state changed, or its contents did.
    DavChanged { account: FolderId },
    /// Unread mail arrived in an inbox while the app was running. `sender`
    /// and `subject` are the newest message's.
    NewMail {
        account: FolderId,
        folder: FolderId,
        count: u32,
        sender: String,
        subject: String,
    },
    /// `AddAccount` failed. Nothing was saved.
    AccountSetupFailed { error: String },
    /// A check for a new version, started by `CheckForUpdate`, finished.
    UpdateChecked {
        newer: Option<crate::updates::Newer>,
        /// Why GitHub could not be asked, if it could not.
        error: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncState {
    /// The account is only being browsed; nothing syncs it.
    NotSyncing,
    /// The index is being rebuilt from the mail files on this computer.
    Indexing,
    /// A password is needed before sync can start.
    NeedsPassword,
    Connecting,
    Syncing,
    /// Up to date and waiting for changes.
    UpToDate,
    /// The connection failed; another attempt is scheduled.
    Offline,
    /// The server refused the password.
    SignInFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub state: SyncState,
    /// A sentence for the status bar, or empty.
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountInfo {
    pub id: FolderId,
    pub name: String,
    /// Empty for an account that is only browsed.
    pub host: String,
    pub username: String,
    pub status: SyncStatus,
    /// How the account sends mail, if that has been set up.
    pub sending: Option<SendingSettings>,
    /// Where mail is fetched from.
    pub port: u16,
    pub encrypted: bool,
    /// Text put at the end of messages written from this account.
    pub signature: String,
    /// The server whose sender checks are believed. Empty if none is known.
    pub checking_server: String,
    /// False while that name is a guess the user has not confirmed.
    pub checking_server_confirmed: bool,
}

/// Who mail is from and which server sends it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendingSettings {
    /// The name recipients see.
    pub name: String,
    /// The address mail is sent from.
    pub address: String,
    pub host: String,
    pub port: u16,
    /// `tls` (usually port 465), `starttls` (usually 587) or `plaintext`.
    pub security: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderInfo {
    pub id: FolderId,
    pub name: String,
    /// Nesting depth in the tree; 0 is an account.
    pub depth: u8,
    pub total: u32,
    pub unread: u32,
    /// What the folder is for, when known: `inbox`, `drafts`, `sent`,
    /// `archive`, `junk` or `trash`.
    pub role: Option<String>,
    /// The categories the server sorts this folder's mail into (Gmail does
    /// this to an inbox), "primary" first. Empty for a folder without any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<CategoryInfo>,
}

/// One of a folder's categories.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryInfo {
    /// `primary`, `promotions`, `social`, `updates` or `forums`.
    pub name: String,
    pub total: u32,
    pub unread: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageRow {
    /// Who the message was sent to, as display text.
    pub recipients: String,
    /// Identifies the message within its account.
    pub id: i64,
    /// Position in the folder's current sort order, or in the search results.
    pub index: u32,
    pub sender_name: String,
    pub sender_address: String,
    /// Unix time, seconds, UTC.
    pub date: i64,
    pub subject: String,
    /// The sender's own text only: no quoted history, no signature.
    pub preview: String,
    pub unread: bool,
    pub flagged: bool,
    pub has_attachment: bool,
    /// In a conversation list: how many messages the conversation has (in
    /// every folder), how many are unread, and who wrote in it. In a
    /// message list: 1, 0 or 1, and empty.
    pub thread_count: u32,
    pub thread_unread: u32,
    pub senders: String,
    /// The sender checks: `verified`, `unverified`, `notChecked` or
    /// `failed`. A failed message gets a warning in the list.
    pub check: String,
}

/// What the composer holds. The same shape is used for a new message, a
/// reply prepared by the core, and a draft reopened for editing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DraftContent {
    /// Recipients as typed: `Name <address>` or bare addresses, separated
    /// by commas or semicolons.
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    /// Plain text.
    pub body: String,
    /// The Message-ID being replied to, without angle brackets.
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub attachments: Vec<DraftAttachment>,
    /// The message this is a reply to. It is marked answered on sending.
    pub reply_to_message: Option<i64>,
    /// The message being forwarded. Its attachments go with it, and it is
    /// marked forwarded on sending.
    pub forward_of: Option<i64>,
    /// The stored draft this replaces when saved or sent.
    pub replaces: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DraftAttachment {
    pub name: String,
    pub mime_type: String,
    pub data_base64: String,
}

/// A message as the reading pane shows it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageView {
    pub id: i64,
    pub subject: String,
    pub sender_name: String,
    pub sender_address: String,
    /// Recipients as display text.
    pub to: String,
    pub cc: String,
    /// Unix time, seconds, UTC. 0 if the message has no usable date.
    pub date: i64,
    /// The HTML body, already made safe to display (see `render.rs`).
    /// `None` if the message has no HTML part.
    pub html: Option<String>,
    /// The plain-text body, if there is one.
    pub text: Option<String>,
    pub attachments: Vec<AttachmentInfo>,
    /// The message tried to load pictures from the network.
    pub remote_content_blocked: bool,
    /// False while only the message's list data has been synced.
    pub downloaded: bool,
    /// Who the message is really from, as far as can be told.
    pub sender_check: SenderCheck,
    /// The message failed its sender checks and is held at arm's length:
    /// its links have been taken out and its attachments cannot be saved.
    pub restricted: bool,
    /// The subject the sender gave, when `subject` is the user's own.
    pub original_subject: Option<String>,
    /// The user has chosen to trust the message despite its failed checks.
    pub trusted: bool,
    /// Pictures on the internet were left in, to be loaded: this sender is
    /// allowed them.
    pub remote_images_shown: bool,
    /// The meeting invitation or cancellation the message carries.
    pub invitation: Option<InvitationView>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InvitationView {
    /// `request` for an invitation, `cancel` for a cancellation.
    pub kind: String,
    pub event: EventContent,
    pub recurring: bool,
    pub organizer: String,
    pub organizer_name: String,
    /// The event is already in one of the user's calendars.
    pub in_calendar: bool,
}

/// What is known about whether a message is from who it says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SenderCheck {
    /// `verified`, `unverified`, `notChecked` or `failed`. Only `verified`
    /// may be shown with a green check.
    pub state: String,
    /// The server whose results these are. Empty if there were none from
    /// the server this account believes.
    pub server: String,
    /// Each check the server recorded.
    pub checks: Vec<CheckLine>,
    /// Where a reply would go, when that is not the sender's address.
    pub reply_to: String,
    /// The reply address is at a different domain than the sender's.
    pub reply_elsewhere: bool,
    /// The message names more than one sender, so it is never verified.
    pub ambiguous_from: bool,
    /// No earlier mail here is from or to this address.
    pub first_time: bool,
    /// The address that earlier mail under this display name came from,
    /// when this message comes from a new one.
    pub name_seen_from: String,
    /// A domain the user hears from that the sender's domain resembles.
    pub lookalike_of: String,
}

/// A calendar-and-contacts account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DavAccountInfo {
    pub id: FolderId,
    pub name: String,
    pub url: String,
    pub username: String,
    pub status: SyncStatus,
    pub collections: Vec<DavCollectionInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DavCollectionInfo {
    pub id: i64,
    pub name: String,
    /// It can hold events / tasks / contacts.
    pub events: bool,
    pub tasks: bool,
    pub contacts: bool,
    /// `#rrggbb`, if the user or the server gave it one.
    pub color: Option<String>,
    /// False if the user has switched it off.
    pub enabled: bool,
}

/// One occurrence of an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventRow {
    pub account: FolderId,
    pub id: i64,
    pub collection: i64,
    pub color: Option<String>,
    pub summary: String,
    pub location: String,
    /// Unix seconds. For an all-day event, midnight UTC of its first day
    /// and of the day after its last: days, not moments.
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub recurring: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRow {
    pub account: FolderId,
    pub id: i64,
    pub collection: i64,
    pub color: Option<String>,
    pub summary: String,
    pub due: Option<i64>,
    /// The due time is a day, not a moment.
    pub due_all_day: bool,
    pub completed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactRow {
    pub account: FolderId,
    pub id: i64,
    pub collection: i64,
    pub name: String,
    pub emails: Vec<String>,
}

/// What the user can set on an event.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventContent {
    pub summary: String,
    pub location: String,
    pub description: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskContent {
    pub summary: String,
    pub description: String,
    /// A day: midnight UTC.
    pub due: Option<i64>,
    pub completed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactContent {
    pub name: String,
    pub emails: Vec<String>,
    pub phones: Vec<String>,
    pub organisation: String,
    pub note: String,
}

/// One event, task or contact in full. Exactly one of the three is set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DavItemView {
    pub id: i64,
    pub collection: i64,
    pub event: Option<EventContent>,
    /// The event repeats. Its times here are the first occurrence's;
    /// changing them moves the whole series.
    pub recurring: bool,
    pub task: Option<TaskContent>,
    pub contact: Option<ContactContent>,
}

/// A signature checked again on this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureLine {
    /// The domain that signed.
    pub domain: String,
    /// `valid`, `mismatch` (the message is not what was signed) or
    /// `unknown` (could not be re-checked, which is not a failure).
    pub outcome: String,
    pub sentence: String,
    /// Whether the signer is the domain in the From line.
    pub aligned: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckLine {
    /// `SPF`, `DKIM` or `DMARC`.
    pub name: String,
    /// `pass`, `fail` or `neutral`.
    pub outcome: String,
    /// The server's own word for the result.
    pub word: String,
    /// One plain sentence.
    pub sentence: String,
    /// Whether the check was about the domain in the From line.
    pub aligned: bool,
}

/// A conversation, oldest message first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadView {
    pub subject: String,
    pub messages: Vec<ThreadMessage>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadMessage {
    pub id: i64,
    /// The folder this copy is in, and its name for display.
    pub folder: FolderId,
    pub folder_name: String,
    /// The message this one replies to, if it is in the conversation.
    pub parent: Option<i64>,
    /// That link was inferred from the subject: the message had no reply
    /// headers.
    pub guessed: bool,
    pub sender_name: String,
    pub sender_address: String,
    /// The user wrote this message.
    pub mine: bool,
    /// The sender checks, as in `MessageRow::check`.
    pub check: String,
    pub recipients: String,
    pub date: i64,
    pub unread: bool,
    pub flagged: bool,
    /// False while only the message's list data has been synced; `text` is
    /// then just the preview.
    pub downloaded: bool,
    /// What the sender wrote, as plain text.
    pub text: String,
    /// The quoted history that was set aside, and how many lines it is.
    pub quoted: String,
    pub quoted_lines: u32,
    /// The signature or disclaimer that was set aside.
    pub signature: String,
    pub attachments: Vec<AttachmentInfo>,
    /// People this message brought into the conversation, compared with
    /// the message it replies to, and people it left out.
    pub added: Vec<String>,
    pub dropped: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentInfo {
    pub name: String,
    pub mime_type: String,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    /// The command could not be decoded.
    BadCommand,
    UnknownFolder,
    UnknownMessage,
    /// The command cannot be carried out as things stand.
    NotPossible,
    /// Another copy of the app has this data folder open.
    AlreadyRunning,
    /// A password guards this and the one given is missing or wrong.
    WrongPassword,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreError {
    pub code: ErrorCode,
    pub message: String,
}

impl CoreError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for CoreError {}
