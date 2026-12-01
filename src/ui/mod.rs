//! 终端界面层：状态、输入、渲染、主题、Markdown 与转录。

pub mod app;
pub mod completion;
pub mod diff;
pub mod input;
pub mod markdown;
pub mod render;
pub mod theme;
pub mod transcript;

pub use app::{
    App, AppOptions, Dialog, PickerItem, PickerKind, ResumeMode, StatusLevel, UiEvent,
    DEFAULT_PRICING,
};
pub use render::{render, render_screen};
