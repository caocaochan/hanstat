//! Transfer the read-only reference once per process. No reader or account required.
#[derive(uniffi::Record)]
pub struct GuideControl {
    pub topic: String,
    pub section: String,
    pub category: String,
    pub group: String,
    pub icons: String,
    pub label: String,
    pub effect: String,
    pub detail: String,
    pub shortcut: String,
}

#[uniffi::export]
pub fn control_guide() -> Vec<GuideControl> {
    hanstat_reading_core::help::controls(true)
        .iter()
        .map(|c| GuideControl {
            topic: c.topic.into(),
            section: c.section.into(),
            category: c.category.into(),
            group: c.group.into(),
            icons: c.icons.into(),
            label: c.label.into(),
            effect: c.effect.into(),
            detail: c.detail.into(),
            shortcut: c.shortcut.into(),
        })
        .collect()
}

#[uniffi::export]
pub fn search_control_guide(
    query: String,
    bindings: std::collections::HashMap<String, String>,
) -> Vec<i32> {
    hanstat_reading_core::help::search(true, &query, |id| {
        bindings.get(id).cloned().unwrap_or_default()
    })
    .into_iter()
    .map(|id| id as i32)
    .collect()
}
