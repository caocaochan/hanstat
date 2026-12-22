//! Book analysis shared by the desktop app and Android: Chinese word
//! segmentation ([`segment`]), Japanese morphology ([`japanese`]), the dictionary checks that clean its output
//! ([`lexicon`]), name discovery ([`discover`]) and counting ([`analyze`]).
//! Korean (Kiwi), the analysis cache and the optional local-LLM review stay
//! on the desktop.

pub mod analyze;
pub mod discover;
pub mod encounters;
pub mod european;
pub mod japanese;
pub mod korean;
pub mod lexicon;
pub mod reader_words;
pub mod segment;
pub mod study_list;

pub use hanstat_reading_core::{chars, extract, script};
