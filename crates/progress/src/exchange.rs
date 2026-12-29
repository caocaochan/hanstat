//! The history between two devices on one connection. Both apps run this.
use hanstat_sync::{lan::HistoryHeld, lan_wire as wire};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{self, Read, Write};

/// Pages that are sent before the first of them is answered. The other device
/// saves one while the next is on its way. Each answer is small, so that both
/// can always go on writing. Older versions take it like this too.
const PAGES_AHEAD: usize = 4;

/// One side of the exchange. For each category the computer (`server`) sends
/// first. `held` is what the other device says it has. If not `send`, this one
/// only receives. `on_page` gets if it was sent, how many entries so far, and
/// of how many (0: an older version doesn't tell).
///
/// Returns what fails at this device. Only a broken connection is an error:
/// books and files follow on it, so the messages always go on to their end.
pub fn exchange(
    stream: &mut (impl Read + Write),
    server: bool,
    mask: u8,
    held: &HistoryHeld,
    send: bool,
    mut apply: impl FnMut(Value) -> Result<Value, String>,
    mut on_page: impl FnMut(bool, u64, u64),
) -> io::Result<Vec<String>> {
    let mut peer = held.device.clone();
    let mut failed = PageProblems::default();
    let start = apply(json!({"op":"resume","held":held,"mask":mask})).unwrap_or_default();
    let total = start["total"].as_u64().unwrap_or(0);
    let (mut sent, mut got) = (0, 0);
    for category in [1u8, 2, 4, 8].into_iter().filter(|n| mask & n != 0) {
        for sends in [server, !server] {
            if !sends {
                loop {
                    let (chunk, _): (Value, _) = wire::read_some(stream)?;
                    if chunk["done"] == true {
                        break;
                    }
                    let checksum = chunk["checksum"].clone();
                    let total = chunk["total"].as_u64().unwrap_or(0);
                    let ack = match apply(json!({"op":"receive","chunk":chunk,"category":category}))
                    {
                        Ok(ack) => ack,
                        Err(e) => {
                            failed.add(1, &e);
                            // The other device goes on with the next one. All are sent again next time.
                            json!({"ack": checksum})
                        }
                    };
                    failed.skipped(&ack);
                    if peer.is_empty() {
                        peer = ack["origin"].as_str().unwrap_or_default().to_owned();
                    }
                    wire::write(stream, &ack)?;
                    got += ack["entries"].as_u64().unwrap_or(0);
                    on_page(false, got, if total > 0 { total.max(got) } else { 0 });
                }
                continue;
            }
            let mut cursor = start["cursor"][category.to_string()].as_i64().unwrap_or(0);
            // The entries of the pages that have no answer yet.
            let mut on_the_way = VecDeque::new();
            let mut last = !send;
            loop {
                while !last && on_the_way.len() < PAGES_AHEAD {
                    let page = apply(
                        json!({"op":"page","cursor":cursor,"category":category,"skip_origin":peer}),
                    );
                    let mut page = page.unwrap_or_else(|e| {
                        failed.add(1, &e);
                        json!({"done":true})
                    });
                    if page["done"] == true {
                        last = true;
                        break;
                    }
                    page["total"] = json!(total);
                    wire::write(stream, &page)?;
                    on_the_way.push_back(page["entries"].as_u64().unwrap_or(0));
                    // A page without one is the last: the other device still waits for "done".
                    cursor = page["cursor"].as_i64().unwrap_or(i64::MAX);
                }
                let Some(entries) = on_the_way.pop_front() else {
                    break;
                };
                wire::read_some::<Value>(stream)?;
                sent += entries;
                // More can have been added meanwhile.
                on_page(true, sent, total.max(sent));
            }
            wire::write(stream, &json!({"done":true}))?;
        }
    }
    Ok(failed.told())
}

/// What could not be synced of the progress history, in one line.
#[derive(Default)]
pub struct PageProblems {
    pages: usize,
    entries: usize,
    first: String,
}

impl PageProblems {
    pub fn add(&mut self, pages: usize, why: &str) {
        self.pages += pages;
        if self.first.is_empty() {
            self.first = why.to_owned();
        }
    }

    /// The entries that were left out of a page that is saved.
    pub fn skipped(&mut self, ack: &serde_json::Value) {
        self.entries += ack["skipped"].as_u64().unwrap_or(0) as usize;
        self.add(0, ack["problem"].as_str().unwrap_or_default());
    }

    pub fn told(self) -> Vec<String> {
        let what = match (self.pages, self.entries) {
            (0, 0) => return Vec::new(),
            (0, n) => format!("{n} entries"),
            (n, 0) => format!("{n} parts"),
            (p, e) => format!("{p} parts and {e} entries"),
        };
        vec![format!(
            "{what} of the progress history were not synced: {}",
            self.first
        )]
    }
}

/// What a sync shows meanwhile. `total` is 0 if an older version doesn't tell it.
pub fn moving(sends: bool, done: u64, total: u64) -> String {
    let way = if sends { "Sending" } else { "Receiving" };
    match total {
        0 => format!("{way} progress history: {} entries", grouped(done)),
        _ => format!(
            "{way} progress history: {} of {} entries",
            grouped(done),
            grouped(total)
        ),
    }
}
/// `12,345`
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
