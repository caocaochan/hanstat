//! UniFFI's generator, and then one change to the Kotlin it wrote: see [`load_when_used`].

use std::collections::BTreeSet;
use std::path::Path;

fn main() {
    uniffi::uniffi_bindgen_main();
    // It ends the process on an error, so the files are there.
    let args: Vec<String> = std::env::args().collect();
    let Some(out) = args
        .iter()
        .position(|a| a == "--out-dir")
        .and_then(|i| args.get(i + 1))
    else {
        return;
    };
    if let Err(e) = rewrite(Path::new(out)) {
        eprintln!("The Kotlin bindings could not be split: {e}");
        std::process::exit(1);
    }
}

fn rewrite(dir: &Path) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            rewrite(&path)?;
        } else if path.extension().is_some_and(|e| e == "kt") {
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            if text.contains("internal object UniffiLib {") {
                std::fs::write(&path, load_when_used(&text)?).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

/// JNA looks up and binds every `external fun` of a class when the class is first used. UniFFI
/// puts all of ours, some 900, into one: 0.2 s of every start on an e-reader, before the first
/// palette or book. Here each function gets an object of its own and is bound when it is first
/// called. The callback tables, which need JNA's slow structures, are handed to Rust before the
/// first object of ours that Rust could call back.
fn load_when_used(text: &str) -> Result<String, String> {
    const LIB: &str = "internal object UniffiLib {";
    const FUN: &str = "external fun ";
    let from = text.find(LIB).ok_or("no UniffiLib")?;
    let to = from
        + text[from..]
            .find("\nprivate fun uniffiCheckContractApiVersion")
            .ok_or("no end of UniffiLib")?;
    let (before, lib, after) = (&text[..from], &text[from..to], &text[to..]);
    let lib = &lib[..=lib.trim_end().rfind('}').ok_or("UniffiLib is not closed")?];

    let register = lib
        .lines()
        .find(|l| l.contains("Native.register(UniffiLib::class.java"))
        .ok_or("UniffiLib does not register itself")?
        .trim();
    let callbacks: Vec<&str> = lib
        .lines()
        .map(str::trim)
        .filter(|l| l.ends_with(".register(this)"))
        .collect();

    // What stays: the head up to the first function, the buffers, and the callback tables.
    let first = lib.find(FUN).ok_or("no functions")?;
    let mut kept = String::new();
    let mut objects = String::new();
    let mut moved = BTreeSet::new();
    let mut rest = &lib[first..lib.len() - 1];
    while let Some(start) = rest.find(FUN) {
        let end = rest[start + FUN.len()..]
            .find(FUN)
            .map_or(rest.len(), |n| start + FUN.len() + n);
        let decl = rest[start..end].trim_end();
        rest = &rest[end..];
        let name = &decl[FUN.len()..decl.find('(').ok_or("a function without arguments")?];
        if !decl.contains("\n    ): ") {
            return Err(format!("{name} is not written as expected"));
        }
        if name.contains("_rustbuffer_") || name.contains("_init_callback_vtable_") {
            kept.push_str(&format!("    {decl}\n"));
        } else {
            let own = register.replace("UniffiLib::class", &format!("UniffiLib_{name}::class"));
            objects.push_str(&format!("internal object UniffiLib_{name} {{\n    init {{ UniffiLib.ensureInitialized(); {own} }}\n    {decl}\n}}\n"));
            moved.insert(name);
        }
    }

    let mut head = lib[..first].trim_end().to_owned();
    for line in &callbacks {
        head = head.replacen(line, "", 1);
    }
    let mut out = String::with_capacity(text.len() + objects.len());
    out.push_str(&call_own(before, &moved)?);
    out.push_str(&head);
    out.push('\n');
    out.push_str(&kept);
    out.push_str("}\n\n");
    out.push_str(
        "/** The tables Rust calls our objects by; set before the first of them has a handle. */\n",
    );
    out.push_str("internal object UniffiCallbackTables {\n    init {\n");
    for line in &callbacks {
        out.push_str(&format!(
            "        {}\n",
            line.replace("(this)", "(UniffiLib)")
        ));
    }
    out.push_str("    }\n    internal fun ensureInitialized() = Unit\n}\n\n");
    out.push_str(&objects);
    out.push_str(&call_own(after, &moved)?);

    // JNA's own classes need each other while they are set up, so two threads must not begin with
    // different ones. All of it happens inside UniffiLib, before the first call makes its status.
    const STATUS: &str = " = UniffiRustCallStatus()\n";
    let at = out.find(STATUS).ok_or("no call status")?;
    let line = out[..at].rfind('\n').ok_or("no call status")? + 1;
    out.insert_str(line, "    UniffiLib.ensureInitialized()\n");

    // The only way for an object of ours to get a handle.
    const INSERT: &str = "    fun insert(obj: T): Long {\n";
    if out.matches(INSERT).count() != 1 {
        return Err("no single UniffiHandleMap.insert".into());
    }
    Ok(out.replacen(
        INSERT,
        &format!("{INSERT}        UniffiCallbackTables.ensureInitialized()\n"),
        1,
    ))
}

/// Points every call of a moved function at its own object.
fn call_own(text: &str, moved: &BTreeSet<&str>) -> Result<String, String> {
    const CALL: &str = "UniffiLib.";
    let mut out = String::with_capacity(text.len() + text.len() / 16);
    let mut rest = text;
    while let Some(at) = rest.find(CALL) {
        let name = &rest[at + CALL.len()..];
        let name = &name[..name
            .find(|c: char| c != '_' && !c.is_ascii_alphanumeric())
            .unwrap_or(name.len())];
        // Not the end of another name, such as IntegrityCheckingUniffiLib.
        let whole = !rest[..at].ends_with(|c: char| c == '_' || c.is_ascii_alphanumeric());
        out.push_str(&rest[..at]);
        if whole && moved.contains(name) {
            out.push_str(&format!("UniffiLib_{name}."));
        } else {
            if whole && name.starts_with("uniffi_") {
                return Err(format!("{name} is called but not declared"));
            }
            out.push_str(CALL);
        }
        rest = &rest[at + CALL.len()..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"internal class UniffiHandleMap<T: Any> {
    fun insert(obj: T): Long {
        return 1
    }
}
private fun call() {
    val status = UniffiRustCallStatus()
}
internal object UniffiLib {
    internal val CLEANER = 1

    init {
        Native.register(UniffiLib::class.java, findLibraryName(componentName = "x"))
        uniffiCallbackInterfaceNews.register(this)
        
    }

    internal fun ensureInitialized() = Unit
    external fun uniffi_x_fn_func_one(`a`: Long,uniffi_out_err: UniffiRustCallStatus, 
    ): RustBuffer.ByValue
    external fun uniffi_x_fn_func_one_more(uniffi_out_err: UniffiRustCallStatus, 
    ): Unit
    external fun uniffi_x_fn_init_callback_vtable_news(`vtable`: News,
    ): Unit
    external fun ffi_x_rustbuffer_free(`buf`: RustBuffer.ByValue,uniffi_out_err: UniffiRustCallStatus, 
    ): Unit

        
}

private fun uniffiCheckContractApiVersion(lib: IntegrityCheckingUniffiLib) {
}
fun one() = UniffiLib.uniffi_x_fn_func_one(1, it) + UniffiLib.uniffi_x_fn_func_one_more(it)
fun free() = UniffiLib.ffi_x_rustbuffer_free(it) + UniffiLib.CLEANER
"#;

    #[test]
    fn every_function_gets_its_own_object() {
        let out = load_when_used(SAMPLE).unwrap();
        assert!(out.contains(
            "internal object UniffiLib_uniffi_x_fn_func_one {\n    init { UniffiLib.ensureInitialized(); Native.register(UniffiLib_uniffi_x_fn_func_one::class.java, findLibraryName(componentName = \"x\")) }\n    external fun uniffi_x_fn_func_one(`a`: Long,"
        ));
        assert!(out.contains("fun one() = UniffiLib_uniffi_x_fn_func_one.uniffi_x_fn_func_one(1, it) + UniffiLib_uniffi_x_fn_func_one_more.uniffi_x_fn_func_one_more(it)"));
        assert_eq!(out.matches("external fun ").count(), 4);
        assert!(
            out.contains("private fun call() {\n    UniffiLib.ensureInitialized()\n    val status")
        );
    }

    #[test]
    fn buffers_and_callback_tables_stay_together() {
        let out = load_when_used(SAMPLE).unwrap();
        let lib = &out[out.find("internal object UniffiLib {").unwrap()
            ..out.find("internal object UniffiCallbackTables").unwrap()];
        assert!(
            lib.contains("fn_init_callback_vtable_news")
                && lib.contains("rustbuffer_free")
                && lib.contains("CLEANER")
        );
        assert!(!lib.contains("register(this)"));
        assert!(out.contains("uniffiCallbackInterfaceNews.register(UniffiLib)"));
        assert!(out.contains(
            "fun insert(obj: T): Long {\n        UniffiCallbackTables.ensureInitialized()\n"
        ));
        assert!(
            out.contains("fun free() = UniffiLib.ffi_x_rustbuffer_free(it) + UniffiLib.CLEANER")
        );
    }

    #[test]
    fn unknown_output_is_an_error() {
        assert!(load_when_used(&SAMPLE.replace("fun insert(obj: T)", "fun put(obj: T)")).is_err());
        assert!(
            load_when_used(&SAMPLE.replace(
                "UniffiLib.uniffi_x_fn_func_one(",
                "UniffiLib.uniffi_x_fn_func_two("
            ))
            .is_err()
        );
    }
}
