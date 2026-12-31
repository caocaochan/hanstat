//! Live catalogue parsers and deterministic EPUB 3 builders shared by desktop
//! and Android: 두루책방 (Duru), Slow Chinese, DuChinese, JJWXC, Gongzicp, and Myrics.

pub mod duchinese;
pub mod duchinese_epub;
pub mod duru;
pub mod gongzicp;
pub mod jjwxc;
pub mod myrics;
pub mod slow_chinese;
pub mod slow_chinese_epub;
pub(crate) mod webnovel_epub;
