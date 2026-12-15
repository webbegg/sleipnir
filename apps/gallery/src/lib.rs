//! Gallery: the UI library's storybook. Each sidebar view is one page of `sleipnir-ui`
//! (foundations first, then a page per component category as they land), and each page is a
//! `--snap` scene, so its golden images in light and dark show every change to what it draws.
//!
//! `cargo run -p sleipnir-gallery` opens it; `--snap out.png --scene NAME` draws one page.
//!
//! A page shows the library's pieces as an app would use them: built from a
//! [`Theme`](sleipnir_ui::foundations::Theme), with no colour or size of its own.

#![forbid(unsafe_code)]

mod blocks;
mod cards;
mod chat;
mod content;
mod data;
mod editor;
mod elements;
mod feedback;
mod forms;
mod foundations;
mod layout;
mod motion;
mod navigation;
mod overlay;
mod page;
mod terminal;

use sleipnir_shell::{AppDef, Config, Scene, View, ViewGroup, views};

/// Gallery.
pub static DEF: AppDef = AppDef {
    config: Config::new(include_str!("../sleipnir.json")),
    version: env!("CARGO_PKG_VERSION"),
    scenes: SCENES,
    bundled: Vec::new,
    features: &[
        &data::tables::Tables,
        &content::diffs::Diffs,
        &editor::diff::DiffDemo,
        &content::media::Media,
        &chat::streaming::Streaming,
        &chat::conversation::Conversation,
        &chat::prompt::PromptDemo,
        &cards::Cards,
        &blocks::onboarding::Onboarding,
        &blocks::dashboard::Dashboard,
        &blocks::settings_page::SettingsPageDemo,
        &blocks::list_detail::ListDetail,
        &blocks::preview_palette::PreviewPaletteDemo,
    ],
    views: VIEWS,
    settings_pages: &[],
    set_locale: None,
    tray_icon: None,
    tray_state: None,
    tray_text: None,
};

/// The library's sections, as the sidebar groups its pages (`docs/ui-library.md`).
static FOUNDATIONS: ViewGroup = ViewGroup { id: "foundations", title: || "Foundations" };
static ELEMENTS: ViewGroup = ViewGroup { id: "elements", title: || "Elements" };
static FORMS: ViewGroup = ViewGroup { id: "forms", title: || "Forms" };
static FEEDBACK: ViewGroup = ViewGroup { id: "feedback", title: || "Feedback" };
static OVERLAY: ViewGroup = ViewGroup { id: "overlay", title: || "Overlay" };
static LAYOUT: ViewGroup = ViewGroup { id: "layout", title: || "Layout" };
static NAVIGATION: ViewGroup = ViewGroup { id: "navigation", title: || "Navigation" };
static DATA: ViewGroup = ViewGroup { id: "data", title: || "Data" };
static CONTENT: ViewGroup = ViewGroup { id: "content", title: || "Content" };
static BLOCKS: ViewGroup = ViewGroup { id: "blocks", title: || "Blocks" };
static TYPE_MOTION: ViewGroup = ViewGroup { id: "type-motion", title: || "Typography & motion" };
static CHAT: ViewGroup = ViewGroup { id: "chat", title: || "Chat" };
static AGENT_CARDS: ViewGroup = ViewGroup { id: "studio-cards", title: || "Agent cards" };
static EDITOR: ViewGroup = ViewGroup { id: "editor", title: || "Editor" };
static TERMINAL: ViewGroup = ViewGroup { id: "terminal", title: || "Terminal" };

/// One view per page, in the order the sidebar lists them under their sections; the first is
/// open at launch.
pub const VIEWS: &[View] = &[
    View { id: "colors", title: || "Colours", render: foundations::colors, group: Some(&FOUNDATIONS) },
    View { id: "type", title: || "Typography", render: foundations::typography, group: Some(&FOUNDATIONS) },
    View { id: "space", title: || "Spacing & radius", render: foundations::space, group: Some(&FOUNDATIONS) },
    View { id: "elevation", title: || "Elevation", render: foundations::elevation, group: Some(&FOUNDATIONS) },
    View { id: "motion", title: || "Motion", render: foundations::motion, group: Some(&FOUNDATIONS) },
    View { id: "buttons", title: || "Buttons & links", render: elements::buttons::page_view, group: Some(&ELEMENTS) },
    View { id: "status", title: || "Tags & status", render: elements::status::page_view, group: Some(&ELEMENTS) },
    View { id: "keys", title: || "Keys", render: elements::keys::page_view, group: Some(&ELEMENTS) },
    View { id: "identity", title: || "Avatars & chips", render: elements::identity::page_view, group: Some(&ELEMENTS) },
    View { id: "inputs", title: || "Inputs", render: forms::inputs::page_view, group: Some(&FORMS) },
    View { id: "choices", title: || "Choices", render: forms::choices::page_view, group: Some(&FORMS) },
    View { id: "pickers", title: || "Pickers", render: forms::pickers::page_view, group: Some(&FORMS) },
    View { id: "values", title: || "Search & values", render: forms::values::page_view, group: Some(&FORMS) },
    View { id: "settings", title: || "Settings rows", render: forms::settings::page_view, group: Some(&FORMS) },
    View { id: "cards", title: || "Cards & drops", render: forms::cards::page_view, group: Some(&FORMS) },
    View { id: "notices", title: || "Alerts & empty states", render: feedback::notices::page_view, group: Some(&FEEDBACK) },
    View { id: "progress", title: || "Progress & loading", render: feedback::progress::page_view, group: Some(&FEEDBACK) },
    View { id: "toasts", title: || "Toasts & states", render: feedback::toasts::page_view, group: Some(&FEEDBACK) },
    View { id: "dialogs", title: || "Dialogs & confirms", render: overlay::dialogs::page_view, group: Some(&OVERLAY) },
    View { id: "menus", title: || "Menus & popovers", render: overlay::menus::page_view, group: Some(&OVERLAY) },
    View { id: "command-palette", title: || "Command palette", render: overlay::palette::page_view, group: Some(&OVERLAY) },
    View { id: "pages", title: || "Pages & sections", render: layout::pages::page_view, group: Some(&LAYOUT) },
    View { id: "panes", title: || "Panes & docks", render: layout::panes::page_view, group: Some(&LAYOUT) },
    View { id: "details", title: || "Lists & details", render: layout::details::page_view, group: Some(&LAYOUT) },
    View { id: "tabs", title: || "Tabs & crumbs", render: navigation::tabs::page_view, group: Some(&NAVIGATION) },
    View { id: "sidebar-nav", title: || "Sidebar nav", render: navigation::sidebar::page_view, group: Some(&NAVIGATION) },
    View { id: "search-keys", title: || "Search & keys", render: navigation::search::page_view, group: Some(&NAVIGATION) },
    View { id: "steps", title: || "Steps & pages", render: navigation::steps::page_view, group: Some(&NAVIGATION) },
    View { id: "lists", title: || "Lists", render: data::lists::page_view, group: Some(&DATA) },
    View { id: "records", title: || "Records", render: data::records::page_view, group: Some(&DATA) },
    View { id: "tables", title: || "Tables & trees", render: data::tables::page_view, group: Some(&DATA) },
    View::new("charts", || "Charts", data::charts::page_view).group(&DATA),
    View::new("prose", || "Prose & code", content::prose::page_view).group(&CONTENT),
    View::new("diffs", || "Diffs", content::diffs::page_view).group(&CONTENT),
    View::new("media", || "Images", content::media::page_view).group(&CONTENT),
    View::new("onboarding", || "Onboarding", blocks::onboarding::page_view).group(&BLOCKS),
    View::new("features", || "Feature store", blocks::features::page_view).group(&BLOCKS),
    View::new("whats-new", || "What's new & states", blocks::whats_new::page_view).group(&BLOCKS),
    View::new("dashboard", || "Dashboard", blocks::dashboard::page_view).group(&BLOCKS),
    View::new("settings-page", || "Settings page", blocks::settings_page::page_view).group(&BLOCKS),
    View::new("list-detail", || "List & detail", blocks::list_detail::page_view).group(&BLOCKS),
    View::new("preview-palette", || "Preview palette", blocks::preview_palette::page_view).group(&BLOCKS),
    View::new("numbers", || "Numbers & timers", motion::numbers::page_view).group(&TYPE_MOTION),
    View::new("words", || "Words", motion::words::page_view).group(&TYPE_MOTION),
    View::new("flights", || "Flights", motion::flights::page_view).group(&TYPE_MOTION),
    View::new("chat-timeline", || "Timeline", chat::timeline::page_view).group(&CHAT),
    View::new("chat-long", || "Long conversation", chat::long::page_view).group(&CHAT),
    View::new("chat-messages", || "Messages", chat::messages::page_view).group(&CHAT),
    View::new("chat-turns", || "Turns", chat::turns::page_view).group(&CHAT),
    View::new("chat-composer", || "Composer", chat::composer::page_view).group(&CHAT),
    View::new("chat-conversation", || "Conversation", chat::conversation::page_view).group(&CHAT),
    View::new("chat-tool-calls", || "Tool calls", chat::tool_calls::page_view).group(&CHAT),
    View::new("chat-cards", || "Console & files", chat::cards::page_view).group(&CHAT),
    View::new("chat-activity", || "Activity", chat::activity::page_view).group(&CHAT),
    View::new("chat-streaming", || "Streaming", chat::streaming::page_view).group(&CHAT),
    View::new("chat-suggestions", || "Suggestions", chat::suggestions::page_view).group(&CHAT),
    View::new("chat-permission", || "Permission", chat::permission::page_view).group(&CHAT),
    View::new("chat-questions", || "Questions", chat::questions::page_view).group(&CHAT),
    View::new("chat-prompt", || "Prompt", chat::prompt::page_view).group(&CHAT),
    View::new("card-facts", || "Fact strip", cards::facts::page_view).group(&AGENT_CARDS),
    View::new("card-response", || "Response card", cards::response::page_view).group(&AGENT_CARDS),
    View::new("card-stack", || "Card stack", cards::stack::page_view).group(&AGENT_CARDS),
    View::new("editor-code-view", || "Code view", editor::code_view::page_view).group(&EDITOR),
    View::new("editor-find", || "Find", editor::find::page_view).group(&EDITOR),
    View::new("editor-editor", || "Editor", editor::edit::page_view).group(&EDITOR),
    View::new("editor-diff", || "Diff", editor::diff::page_view).group(&EDITOR),
    View::new("terminal", || "Terminal", terminal::page_view).group(&TERMINAL),
];

/// A scene per page but the first, which the start draws.
pub const SCENES: &[Scene] = &[
    ("type", |s| views::open(s, "type")),
    ("space", |s| views::open(s, "space")),
    ("elevation", |s| views::open(s, "elevation")),
    ("motion", |s| views::open(s, "motion")),
    ("buttons", |s| views::open(s, "buttons")),
    ("status", |s| views::open(s, "status")),
    ("keys", |s| views::open(s, "keys")),
    ("identity", |s| views::open(s, "identity")),
    ("inputs", |s| views::open(s, "inputs")),
    ("choices", |s| views::open(s, "choices")),
    ("pickers", |s| views::open(s, "pickers")),
    ("values", |s| views::open(s, "values")),
    ("settings", |s| views::open(s, "settings")),
    ("cards", |s| views::open(s, "cards")),
    ("notices", |s| views::open(s, "notices")),
    ("progress", |s| views::open(s, "progress")),
    ("toasts", |s| views::open(s, "toasts")),
    ("dialogs", |s| views::open(s, "dialogs")),
    ("menus", |s| views::open(s, "menus")),
    ("command-palette", |s| views::open(s, "command-palette")),
    ("pages", |s| views::open(s, "pages")),
    ("panes", |s| views::open(s, "panes")),
    ("details", |s| views::open(s, "details")),
    ("tabs", |s| views::open(s, "tabs")),
    ("sidebar-nav", |s| views::open(s, "sidebar-nav")),
    ("search-keys", |s| views::open(s, "search-keys")),
    ("steps", |s| views::open(s, "steps")),
    ("lists", |s| views::open(s, "lists")),
    ("records", |s| views::open(s, "records")),
    ("tables", |s| views::open(s, "tables")),
    ("charts", |s| views::open(s, "charts")),
    ("prose", |s| views::open(s, "prose")),
    ("diffs", |s| views::open(s, "diffs")),
    ("media", |s| views::open(s, "media")),
    ("lightbox", |s| {
        views::open(s, "media");
        content::media::open_lightbox(s);
    }),
    ("onboarding", |s| views::open(s, "onboarding")),
    ("onboarding-permissions", |s| {
        views::open(s, "onboarding");
        blocks::onboarding::go(s, blocks::onboarding::Step::Permissions);
    }),
    ("onboarding-ready", |s| {
        views::open(s, "onboarding");
        blocks::onboarding::go(s, blocks::onboarding::Step::Ready);
    }),
    ("features", |s| views::open(s, "features")),
    ("whats-new", |s| views::open(s, "whats-new")),
    ("dashboard", |s| views::open(s, "dashboard")),
    ("settings-page", |s| views::open(s, "settings-page")),
    ("list-detail", |s| views::open(s, "list-detail")),
    ("preview-palette", |s| views::open(s, "preview-palette")),
    ("preview-palette-open", |s| {
        views::open(s, "preview-palette");
        blocks::preview_palette::open_palette(s);
    }),
    ("numbers", |s| views::open(s, "numbers")),
    ("words", |s| views::open(s, "words")),
    ("flights", |s| views::open(s, "flights")),
    ("chat-timeline", |s| views::open(s, "chat-timeline")),
    ("chat-long", |s| views::open(s, "chat-long")),
    ("chat-messages", |s| views::open(s, "chat-messages")),
    ("chat-turns", |s| views::open(s, "chat-turns")),
    ("chat-composer", |s| views::open(s, "chat-composer")),
    ("chat-conversation", |s| views::open(s, "chat-conversation")),
    ("chat-tool-calls", |s| views::open(s, "chat-tool-calls")),
    ("chat-cards", |s| views::open(s, "chat-cards")),
    ("chat-activity", |s| views::open(s, "chat-activity")),
    ("chat-streaming", |s| views::open(s, "chat-streaming")),
    ("chat-suggestions", |s| views::open(s, "chat-suggestions")),
    ("chat-permission", |s| views::open(s, "chat-permission")),
    ("chat-questions", |s| views::open(s, "chat-questions")),
    ("chat-prompt", |s| views::open(s, "chat-prompt")),
    ("card-facts", |s| views::open(s, "card-facts")),
    ("card-response", |s| views::open(s, "card-response")),
    ("card-response-note", |s| {
        views::open(s, "card-response");
        cards::response::show(s, cards::response::Kind::Note);
    }),
    ("card-response-past", |s| {
        views::open(s, "card-response");
        cards::response::show(s, cards::response::Kind::Past);
    }),
    ("card-stack", |s| views::open(s, "card-stack")),
    ("editor-code-view", |s| views::open(s, "editor-code-view")),
    ("editor-find", |s| views::open(s, "editor-find")),
    ("editor-editor", |s| views::open(s, "editor-editor")),
    ("editor-diff", |s| views::open(s, "editor-diff")),
    ("editor-diff-find", |s| {
        views::open(s, "editor-diff");
        editor::diff::open_find(s, "port");
    }),
    ("terminal", |s| views::open(s, "terminal")),
];
