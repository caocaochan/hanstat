//! Whole syncs over a loopback connection, with a phone that knows
//! [`wire::WIRE`] and with an older one.

use super::tests::PinVerifier;
use super::*;
use crate::dict::format::{META, Meta, VERSION};
use hanstat_reading_core::position::BookPosition;
use hanstat_sync::lan::{AssetOffer, BookFormat, Choice};
use hanstat_sync::lan_wire::Parts;
use rustls::pki_types::ServerName;
use sha2::{Digest, Sha256};
use std::thread::JoinHandle;

pub type Phone = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

pub fn connect(port: u16, fingerprint: &str) -> Phone {
    let config = rustls::ClientConfig::builder_with_protocol_versions(&[&rustls::version::TLS13])
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinVerifier {
            fingerprint: fingerprint.to_owned(),
        }))
        .with_no_client_auth();
    let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let name = ServerName::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST).into());
    let conn = rustls::ClientConnection::new(Arc::new(config), name).unwrap();
    rustls::StreamOwned::new(conn, tcp)
}

pub fn input(dir: &Path) -> SessionInput {
    SessionInput {
        offers: vec![],
        settings: PortableSettings::default(),
        sessions: vec![],
        tombstones: SyncTombstones::default(),
        shelf: BTreeMap::new(),
        books_dir: dir.join("books"),
        audio_dir: dir.join("audio"),
        assets: vec![],
        assets_dir: dir.join("app"),
        notes: vec![],
    }
}

#[derive(Default)]
struct Outcome {
    error: Option<String>,
    applied: Option<AppliedTransfer>,
    partial: Vec<String>,
    steps: Vec<Step>,
}

/// The computer's side: it takes and sends everything the phone wants.
fn serve(
    dir: &Path,
    version: u32,
    prepare: Duration,
    input: SessionInput,
) -> (Phone, JoinHandle<Outcome>) {
    let identity = DesktopIdentity::load_or_create_in(dir).unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let tls = identity.tls_config().unwrap();
    let server = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        let mut stream = Tls::new(rustls::ServerConnection::new(tls).unwrap(), socket);
        let (give, receive) = mpsc::channel();
        let (plan, approved) = mpsc::channel();
        let (receipt, applied) = mpsc::channel();
        std::thread::spawn(move || {
            std::thread::sleep(prepare);
            let _ = give.send(Ok(input));
        });
        let out = Mutex::new(Outcome::default());
        let session = Session {
            wire: version,
            input: receive,
            approved,
            applied,
            grant: None,
            shared: None,
            differed: None,
        };
        let result = exchange(&mut stream, session, &|event| {
            let mut out = out.lock().unwrap();
            match event {
                Event::Review { proposal, .. } => {
                    let p = *proposal;
                    let upload = p.upload.iter().map(|o| Choice {
                        id: o.id.clone(),
                        file: o.bytes.is_some(),
                        ..Default::default()
                    });
                    plan.send(TransferPlan {
                        upload: upload.collect(),
                        download: p.download,
                        download_assets: p.download_assets,
                        upload_assets: p.upload_assets.iter().map(AssetOffer::key).collect(),
                        ..Default::default()
                    })
                    .unwrap();
                }
                Event::Applying(a) => {
                    out.applied = Some(*a);
                    receipt.send(Receipt::default()).unwrap();
                }
                Event::Partial { books, assets } => {
                    out.partial = books.into_iter().map(|b| b.id).collect();
                    out.partial.extend(assets.iter().map(AssetOffer::key));
                }
                Event::Progress(p) => out.steps.push(p.step),
                _ => {}
            }
        });
        let mut out = out.into_inner().unwrap();
        out.error = result.err().map(|e| e.to_string());
        out
    });
    (connect(port, &identity.fingerprint), server)
}

/// The next message, and how often the computer said before that it is busy.
fn message<T: serde::de::DeserializeOwned>(phone: &mut Phone) -> (T, usize) {
    let mut busy = 0;
    loop {
        // `read_frame` skips the busy messages.
        let mut size = [0; 4];
        phone.read_exact(&mut size).unwrap();
        let mut bytes = vec![0; u32::from_be_bytes(size) as usize];
        phone.read_exact(&mut bytes).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        if v.get("busy").is_none() {
            return (serde_json::from_value(v).unwrap(), busy);
        }
        busy += 1;
    }
}

fn book(dir: &Path, text: &str, format: BookFormat) -> LocalOffer {
    let id = hex(&Sha256::digest(text.as_bytes()));
    let path = dir.join(format!("{id}.txt"));
    std::fs::write(&path, text).unwrap();
    LocalOffer {
        offer: Offer {
            title: text.chars().take(8).collect(),
            filename: "book.txt".into(),
            format,
            bytes: Some(text.len() as u64),
            place: Some(Place {
                locator: BookPosition {
                    spine: 0,
                    source: 2,
                },
                revision: hex(&Sha256::digest(b"rev")),
                base: None,
                passage: None,
                history: vec![],
                updated_at: 0,
            }),
            id,
            options: None,
            shelf: None,
            saved_items: None,
            audio_files: vec![],
            added_at: 0,
        },
        path,
        audio_paths: BTreeMap::new(),
    }
}

/// 601 books: number 600 is not the EPUB its name says.
fn books(dir: &Path) -> Vec<LocalOffer> {
    (0..600)
        .map(|n| {
            book(
                dir,
                &format!("第{n}本书。江面起雾时，渡口只剩下一盏灯。"),
                BookFormat::Txt,
            )
        })
        .chain([book(dir, "坏掉的书", BookFormat::Epub)])
        .map(|mut b| {
            if b.offer.format == BookFormat::Epub {
                let path = b.path.with_extension("epub");
                std::fs::rename(&b.path, &path).unwrap();
                b.path = path;
                b.offer.filename = "book.epub".into();
            }
            b
        })
        .collect()
}

fn pick(o: &Offer) -> Choice {
    Choice {
        id: o.id.clone(),
        file: true,
        ..Default::default()
    }
}

/// Receive one file and check its hash.
fn receive(phone: &mut Phone, stop: u64) -> (wire::FileHead, Vec<u8>) {
    let head: wire::FileHead = wire::read(phone).unwrap();
    let (mut all, mut buf) = (vec![], vec![]);
    while (all.len() as u64) < stop && wire::read_chunk(phone, &mut buf).unwrap() > 0 {
        all.extend_from_slice(&buf);
    }
    (head, all)
}

#[test]
fn slow_start_many_books_and_a_damaged_one() {
    let dir = tempfile::tempdir().unwrap();
    let books = books(dir.path());
    let (gone, good) = (books[1].path.clone(), books[2].path.clone());
    let mut input = input(dir.path());
    input.offers = books;
    let (mut phone, server) = serve(dir.path(), wire::WIRE, Duration::from_millis(900), input);
    let (mut manifest, busy) = message::<Manifest>(&mut phone);
    assert!(busy >= 1, "{busy}");
    let mut more = manifest.more;
    while more {
        let next: Manifest = wire::read(&mut phone).unwrap();
        more = next.more;
        manifest.absorb(next);
    }
    assert_eq!(manifest.offers.len(), 601);
    let placed = manifest.offers.iter().filter(|o| o.place.is_some());
    assert_eq!(placed.count(), 600);
    assert!(manifest.offers[600].place.is_none());

    // One of the two is deleted in the meantime. The other still arrives.
    std::fs::remove_file(gone).unwrap();
    let proposal = Proposal {
        download: vec![pick(&manifest.offers[1]), pick(&manifest.offers[2])],
        ..Default::default()
    };
    wire::write_parts(&mut phone, proposal).unwrap();
    let (plan, _): (TransferPlan, _) = wire::read_parts(&mut phone).unwrap();
    assert_eq!(plan.download.len(), 1);
    assert_eq!(plan.download[0].id, manifest.offers[2].id);
    let (head, bytes) = receive(&mut phone, u64::MAX);
    assert_eq!(head.key, wire::book_key(&manifest.offers[2].id));
    assert_eq!(bytes, std::fs::read(good).unwrap());
    let end: wire::FileEnd = wire::read(&mut phone).unwrap();
    assert_eq!(end.sha256, manifest.offers[2].id);
    // The phone is saving: longer than the computer would wait in silence.
    wire::write_busy(&mut phone, "saving").unwrap();
    wire::write(&mut phone, &Receipt::default()).unwrap();
    let _: Receipt = wire::read(&mut phone).unwrap();
    let out = server.join().unwrap();
    assert_eq!(out.error, None);
    assert!(out.steps.contains(&Step::Sending));
    let errors = out.applied.unwrap().errors.join("\n");
    assert!(errors.contains("坏掉的书") && errors.contains(&manifest.offers[1].title));
    assert_eq!(errors.lines().count(), 2, "{errors}");
}

#[test]
fn an_older_phone_gets_one_list_it_can_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut input = input(dir.path());
    input.offers = books(dir.path());
    let first = std::fs::read(&input.offers[0].path).unwrap();
    let (mut phone, server) = serve(dir.path(), 0, Duration::from_millis(900), input);
    let (manifest, busy) = message::<Manifest>(&mut phone);
    assert_eq!((busy, manifest.more, manifest.wire), (0, false, 0));
    lan::validate_offers(&manifest.offers).unwrap();
    assert_eq!(manifest.offers.len(), lan::MAX_BOOKS);
    let proposal = Proposal {
        download: vec![pick(&manifest.offers[0])],
        ..Default::default()
    };
    write_frame(&mut phone, &proposal).unwrap();
    let plan: TransferPlan = read_frame(&mut phone).unwrap();
    assert_eq!(plan.download.len(), 1);
    let mut got = vec![0; first.len()];
    phone.read_exact(&mut got).unwrap();
    assert_eq!(got, first);
    write_frame(&mut phone, &Receipt::default()).unwrap();
    let _: Receipt = read_frame(&mut phone).unwrap();
    let errors = server.join().unwrap().applied.unwrap().errors;
    assert!(errors.iter().any(|e| e.contains("101 books")), "{errors:?}");
}

/// A dictionary of 12 MB, and its offer.
fn dictionary(dir: &Path) -> AssetOffer {
    std::fs::create_dir_all(dir).unwrap();
    let meta = Meta {
        version: VERSION,
        title: "大辞典".into(),
        revision: "1".into(),
        ..Default::default()
    };
    std::fs::write(dir.join(META), serde_json::to_vec(&meta).unwrap()).unwrap();
    let data: Vec<u8> = (0..3_000_000u32).flat_map(u32::to_le_bytes).collect();
    std::fs::write(dir.join("gloss.bin"), data).unwrap();
    AssetOffer {
        kind: "dict_bundle".into(),
        name: hanstat_sync::sync_assets::dict_slug("大辞典"),
        bytes: Source::open(dir).unwrap().bytes(),
        added_at: 1,
        modified_at: 1,
        title: "大辞典".into(),
        revision: "1".into(),
        ..Default::default()
    }
}

/// Send the dictionary as the phone would, but only up to `stop`.
fn send(phone: &mut Phone, key: &str, from: &Path, offset: u64, stop: u64) {
    let mut source = Source::open(from).unwrap();
    source.skip(offset).unwrap();
    let files = source.parts().iter().map(|p| wire::FilePart {
        name: p.name.clone(),
        bytes: p.bytes,
    });
    let head = wire::FileHead {
        key: key.to_owned(),
        offset,
        files: files.collect(),
        error: String::new(),
    };
    wire::write(phone, &head).unwrap();
    let (mut buf, mut at) = (vec![0; transfer::CHUNK], offset);
    loop {
        let n = source.read(&mut buf).unwrap();
        wire::write_chunk(phone, &buf[..n]).unwrap();
        at += n as u64;
        if n == 0 {
            break;
        }
        if at >= stop {
            phone.flush().unwrap();
            return;
        }
    }
    let end = wire::FileEnd {
        sha256: source.finish(),
        error: String::new(),
    };
    wire::write(phone, &end).unwrap();
}

#[test]
fn a_dropped_dictionary_goes_on_where_it_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("phone-dict");
    let offer = dictionary(&from);
    let key = offer.key();
    let upload = |stop: u64| {
        let (mut phone, server) = serve(dir.path(), wire::WIRE, Duration::ZERO, input(dir.path()));
        let (_, _): (Manifest, _) = wire::read_parts(&mut phone).unwrap();
        let proposal = Proposal {
            upload_assets: vec![offer.clone()],
            ..Default::default()
        };
        wire::write_parts(&mut phone, proposal).unwrap();
        let (plan, _): (TransferPlan, _) = wire::read_parts(&mut phone).unwrap();
        assert_eq!(plan.upload_assets, std::slice::from_ref(&key));
        let have = plan.have.get(&key).copied().unwrap_or(0);
        wire::write(&mut phone, &Receipt::default()).unwrap();
        send(&mut phone, &key, &from, have, stop);
        if stop == u64::MAX {
            let _: Receipt = wire::read(&mut phone).unwrap();
        }
        drop(phone);
        (have, server.join().unwrap())
    };
    let (have, out) = upload(9_000_000);
    assert_eq!(have, 0);
    assert!(out.error.is_some() && out.applied.is_none() && out.partial.is_empty());
    let (have, out) = upload(u64::MAX);
    assert!(have > 8_000_000, "{have}");
    assert_eq!(out.error, None);
    let applied = out.applied.unwrap();
    assert_eq!(applied.errors, Vec::<String>::new());
    assert_eq!(applied.assets_stored, std::slice::from_ref(&offer));
    let there = crate::dict::bundle::list(&dir.path().join("app/dictionaries"));
    assert_eq!(there.len(), 1);
    assert_eq!(
        std::fs::read(there[0].dir.join("gloss.bin")).unwrap(),
        std::fs::read(from.join("gloss.bin")).unwrap()
    );
    let left = std::fs::read_dir(dir.path().join("app/.sync-partial"));
    assert_eq!(left.map_or(0, Iterator::count), 0);
}

#[test]
fn a_phone_goes_on_with_a_dictionary_from_here() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("pc-dict");
    let offer = dictionary(&from);
    let key = offer.key();
    let to = dir.path().join("phone");
    let mut have = 0;
    for stop in [9_000_000, u64::MAX] {
        let mut input = input(dir.path());
        input.assets = vec![LocalAsset {
            offer: offer.clone(),
            path: from.clone(),
        }];
        let (mut phone, server) = serve(dir.path(), wire::WIRE, Duration::ZERO, input);
        let (_, _): (Manifest, _) = wire::read_parts(&mut phone).unwrap();
        let proposal = Proposal {
            download_assets: vec![key.clone()],
            have: BTreeMap::from([(key.clone(), have)]),
            ..Default::default()
        };
        wire::write_parts(&mut phone, proposal).unwrap();
        let (_, _): (TransferPlan, _) = wire::read_parts(&mut phone).unwrap();
        let (head, bytes) = receive(&mut phone, stop);
        assert_eq!(head.offset, have);
        let parts = head.files.into_iter().map(|p| transfer::Part {
            name: p.name,
            bytes: p.bytes,
        });
        let mut sink = Sink::open(&to, &key, "1", parts.collect(), head.offset);
        sink.write(&bytes);
        if stop == u64::MAX {
            let end: wire::FileEnd = wire::read(&mut phone).unwrap();
            assert!(bytes.len() < 4_000_000);
            let folder = sink.finish(&end.sha256).unwrap();
            assert_eq!(
                std::fs::read(folder.join("gloss.bin")).unwrap(),
                std::fs::read(from.join("gloss.bin")).unwrap()
            );
            wire::write(&mut phone, &Receipt::default()).unwrap();
            let _: Receipt = wire::read(&mut phone).unwrap();
            assert_eq!(server.join().unwrap().error, None);
        } else {
            drop(sink);
            drop(phone);
            assert!(server.join().unwrap().error.is_some());
            have = transfer::have(&to, &key, "1");
            assert!(have >= stop);
        }
    }
}

/// One damaged thing of each kind, on both devices. The rest is synced.
#[test]
fn damaged_entries_do_not_stop_a_sync() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let hex = |c: char| c.to_string().repeat(64);
    let mut input = input(dir.path());
    input.offers = vec![
        book(dir.path(), "好书", BookFormat::Txt),
        book(dir.path(), "名字不对", BookFormat::Txt),
    ];
    input.offers[1].offer.filename = "a/b\u{1}.txt".into();
    input.settings.skip_hapax = Some(true);
    input.settings.theme = Some(lan::ThemeSettings {
        id: "x".into(),
        dark: true,
        paper: "red".into(),
        ink: "#000000".into(),
    });
    input.tombstones.deleted_books = BTreeMap::from([("nonsense".into(), 5), (hex('a'), 5)]);
    let (mut phone, server) = serve(dir.path(), wire::WIRE, Duration::ZERO, input);

    // What the computer sends is valid, so an older phone takes it too.
    let (manifest, left_out): (Manifest, _) = wire::read_parts(&mut phone).unwrap();
    assert_eq!(left_out, 0);
    lan::validate_offers(&manifest.offers).unwrap();
    lan::validate_settings(&manifest.settings).unwrap();
    lan::validate_tombstones(&manifest.tombstones).unwrap();
    assert_eq!(
        (manifest.offers.len(), manifest.settings.skip_hapax),
        (2, Some(true))
    );
    assert!(manifest.settings.theme.is_none());
    assert_eq!(manifest.tombstones.deleted_books.len(), 1);
    assert!(
        manifest.notes.iter().any(|n| n.contains("theme")),
        "{:?}",
        manifest.notes
    );

    let text = "手机上的书";
    let id = hex_of(text);
    let offer = |id: &str, title: &str| {
        json!({"id": id, "title": title, "filename": "book.txt", "format": "txt",
            "bytes": text.len(), "place": null})
    };
    let mut damaged = offer(&hex('b'), "坏");
    damaged["format"] = "a format of a later version".into();
    let mut odd = offer(&id, "手机");
    // As org.json writes a number that is too large for it.
    odd["place"] = json!({"locator": {"spine": 0, "source": 1.757595773650582e19},
        "revision": hex('c'), "base": null});
    let proposal = json!({
        "download": [
            {"id": manifest.offers[0].id, "file": true, "place": true},
            {"id": hex('d'), "file": true, "place": false},
            {"id": 5},
        ],
        "upload": [odd, damaged],
        "download_settings": {"theme": true, "skip_hapax": true},
        "upload_settings": {"skip_hapax": false, "typography": {"font_size": "large"},
            "updated_at": {"skip_hapax": 1.757e19}},
        "download_sessions": true,
        "upload_sessions": [{"id": "s"}],
        "download_assets": ["fonts/none.ttf"],
        "upload_assets": [{"kind": "?"}],
        "tombstones": {"deleted_books": {"nonsense": 5}, "stats_reset_at": 1.8e19},
        "have": {"x": 1.9e19},
    });
    wire::write(&mut phone, &proposal).unwrap();
    let (plan, _): (TransferPlan, _) = wire::read_parts(&mut phone).unwrap();
    assert_eq!(plan.download.len(), 1);
    assert!(plan.download[0].file && plan.download_assets.is_empty());
    assert_eq!(plan.upload.len(), 1);
    assert_eq!(plan.upload[0].id, id);
    let (_, bytes) = receive(&mut phone, u64::MAX);
    assert_eq!(bytes, "好书".as_bytes());
    let _: wire::FileEnd = wire::read(&mut phone).unwrap();
    // A receipt that names things nobody agreed on.
    let receipt = json!({"stored": [manifest.offers[0].id, hex('d'), 7], "sessions": 1.5e19,
        "settings": {"theme": true}, "errors": ["one"], "later": {}});
    wire::write(&mut phone, &receipt).unwrap();
    let path = dir.path().join("phone.txt");
    std::fs::write(&path, text).unwrap();
    send(&mut phone, &wire::book_key(&id), &path, 0, u64::MAX);
    let _: Receipt = wire::read(&mut phone).unwrap();
    let out = server.join().unwrap();
    assert_eq!(out.error, None);
    let applied = out.applied.unwrap();
    assert_eq!(applied.files.len(), 1);
    assert_eq!(applied.phone.stored, [manifest.offers[0].id.clone()]);
    assert_eq!(
        (applied.phone.sessions, applied.phone.settings.any()),
        (0, false)
    );
    assert_eq!(applied.phone.errors, ["one"]);
    assert!(applied.tombstones.deleted_books.is_empty());
    let errors = applied.errors.join("\n");
    assert!(errors.contains("from the phone"), "{errors}");
}

fn hex_of(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}
