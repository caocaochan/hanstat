//! Segmentation models are not bundled (their licences differ from this
//! project's). They are downloaded on first use from their official Hugging
//! Face repositories or GitHub releases, pinned to an exact commit or release
//! and verified by SHA-256, then cached in `models` in [`cache_dir`]
//! (`%LOCALAPPDATA%\hanstat\models`; override: `HANSTAT_MODEL_DIR`).

use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub struct ModelFile {
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
    /// What to keep of the download.
    pub unpack: Unpack,
}

/// One file taken out of a downloaded archive.
pub struct Member {
    /// Path inside the archive (`/`-separated).
    pub path: &'static str,
    /// File name it is saved as in the model folder.
    pub name: &'static str,
    /// Expected size; 0 when not known in advance (the archive was verified
    /// by its SHA-256, and members are written under a temporary name).
    pub size: u64,
}

pub enum Unpack {
    /// Keep the download as is, named [`ModelFile::name`].
    Keep,
    /// Extract these members of a ZIP archive, then delete the archive.
    Zip(&'static [Member]),
    /// Extract these members of a gzip-compressed tar archive, then delete the archive.
    TarGz(&'static [Member]),
}

impl ModelFile {
    /// Everything this file provides is in `dir` with the expected size.
    fn is_present(&self, dir: &Path) -> bool {
        let ok = |name: &str, size: u64| {
            std::fs::metadata(dir.join(name)).is_ok_and(|m| size == 0 || m.len() == size)
        };
        match self.unpack {
            Unpack::Keep => ok(self.name, self.size),
            Unpack::Zip(ms) | Unpack::TarGz(ms) => ms.iter().all(|m| ok(m.name, m.size)),
        }
    }
}

pub struct Model {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub licence: &'static str,
    pub homepage: &'static str,
    pub files: &'static [ModelFile],
}

macro_rules! kiwi_url {
    ($name:literal) => {
        concat!(
            "https://github.com/bab2min/Kiwi/releases/download/v0.24.1/",
            $name
        )
    };
}

macro_rules! kiwi_weights {
    ($($name:literal = $size:literal),+ $(,)?) => {
        ModelFile {
            name: "kiwi_model_v0.24.1_base.tgz",
            url: kiwi_url!("kiwi_model_v0.24.1_base.tgz"),
            sha256: "50d163e1af817444ef21f7ec5ea07ef69fb347282d57a6b49260f2039d4dc346",
            size: 87_967_233,
            unpack: Unpack::TarGz(&[$(Member {
                path: concat!("models/cong/base/", $name), name: $name, size: $size,
            }),+]),
        }
    };
}

const KIWI_WEIGHTS: ModelFile = kiwi_weights! {
    "sj.morph" = 8_462_892,
    "default.dict" = 3_090_954,
    "dialect.dict" = 644,
    "multi.dict" = 12_064_440,
    "typo.dict" = 395,
    "combiningRule.txt" = 3611,
    "cong.mdl" = 75_854_705,
    "extract.mdl" = 17_370,
    "nounchr.mdl" = 9_734_234,
};

#[cfg(all(windows, target_arch = "x86_64"))]
const KIWI_RUNTIME: Option<ModelFile> = Some(ModelFile {
    name: "kiwi_win_x64_v0.24.1.zip",
    url: kiwi_url!("kiwi_win_x64_v0.24.1.zip"),
    sha256: "857576c5e8492ec66f8327e35572b20f286b092a8e760fe780ace1a99afc3b30",
    size: 38_261_195,
    unpack: Unpack::Zip(&[Member {
        path: "lib/kiwi.dll",
        name: "kiwi.dll",
        size: 23_307_264,
    }]),
});

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const KIWI_RUNTIME: Option<ModelFile> = Some(ModelFile {
    name: "kiwi_lnx_x86_64_v0.24.1.tgz",
    url: kiwi_url!("kiwi_lnx_x86_64_v0.24.1.tgz"),
    sha256: "534f3b507784ea0f2c26884a13c22f2bfa573f86b6c20b9856feb9050a88f47a",
    size: 75_394_334,
    unpack: Unpack::TarGz(&[Member {
        path: "lib/libkiwi.so.0.24.1",
        name: "libkiwi.so",
        size: 58_594_768,
    }]),
});

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const KIWI_RUNTIME: Option<ModelFile> = Some(ModelFile {
    name: "kiwi_mac_arm64_v0.24.1.tgz",
    url: kiwi_url!("kiwi_mac_arm64_v0.24.1.tgz"),
    sha256: "510680643980c4af94bee57151020b6373a098bac809084e7cb26080fc5bd9b9",
    size: 41_371_847,
    unpack: Unpack::TarGz(&[Member {
        path: "lib/libkiwi.0.24.1.dylib",
        name: "libkiwi.dylib",
        size: 28_742_272,
    }]),
});

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
const KIWI_RUNTIME: Option<ModelFile> = None;

pub const KIWI: Option<Model> = match KIWI_RUNTIME {
    Some(runtime) => Some(Model {
        id: "kiwi-cong-0.24.1",
        title: "Kiwi CoNg 0.24.1",
        description: "Korean word segmentation for analysis and read-aloud.",
        licence: "Apache-2.0",
        homepage: "https://github.com/bab2min/Kiwi/releases/tag/v0.24.1",
        files: &[runtime, KIWI_WEIGHTS],
    }),
    None => None,
};

pub const LTP: Model = Model {
    id: "ltp-legacy",
    title: "LTP legacy CWS model (HIT-SCIR)",
    description: "The default Chinese word segmenter for text analysis.",
    licence: "LTP licence: free for universities, research institutes and individual researchers; commercial use requires a paid licence from HIT-SCIR.",
    homepage: "https://huggingface.co/LTP/legacy",
    files: &[ModelFile {
        name: "cws_model.bin",
        url: "https://huggingface.co/LTP/legacy/resolve/aca6c995c6ca7ab2e4cba4af34964bcc37742fe9/cws_model.bin",
        sha256: "28fc2db628b27d4f69162d697d2294671784c7a61e0b4ce414e31060cfd20592",
        size: 31_977_765,
        unpack: Unpack::Keep,
    }],
};

macro_rules! llama_url {
    ($f:literal) => {
        concat!(
            "https://github.com/ggml-org/llama.cpp/releases/download/b12464/",
            $f
        )
    };
}

/// llama.cpp's server from its b12464 release: the one program the writing-
/// style rating runs (see `crate::style`), with the libraries it loads. On
/// Windows and Linux the Vulkan build, which uses any GPU with a Vulkan
/// driver (NVIDIA, AMD, Intel) and falls back to the CPU, choosing the CPU
/// library built for the processor (`ggml-cpu-*`); on macOS the Metal build.
/// macOS and Linux load the libraries by their versioned names
/// (`@rpath/libllama.1.dylib`, `libllama.so.1`, the archive's symlinks), so
/// each is saved under that name. Only Windows x64, macOS arm64 and Linux
/// x86_64 are wired up; elsewhere [`LLAMA_SERVER`] is `None`.
#[cfg(all(windows, target_arch = "x86_64"))]
mod llama_bin {
    use super::*;
    macro_rules! m {
        ($($f:literal = $size:literal),* $(,)?) => {
            &[$(Member { path: $f, name: $f, size: $size }),*]
        };
    }
    pub const SERVER: Option<&str> = Some("llama-server.exe");
    pub const FILES: &[ModelFile] = &[ModelFile {
        name: "llama-b12464-bin-win-vulkan-x64.zip",
        url: llama_url!("llama-b12464-bin-win-vulkan-x64.zip"),
        sha256: "839455639ced0f6ad50e971d37c89050e0e8b952c12e1c62a78823940fb93073",
        size: 38_354_249,
        unpack: Unpack::Zip(m![
            "llama-server.exe" = 9_728,
            "llama-server-impl.dll" = 10_356_224,
            "llama-common.dll" = 8_592_384,
            "llama.dll" = 3_910_144,
            "mtmd.dll" = 2_576_384,
            "ggml.dll" = 78_848,
            "ggml-base.dll" = 832_000,
            "ggml-vulkan.dll" = 42_398_720,
            "ggml-rpc.dll" = 234_496,
            "libomp.dll" = 768_000,
            "ggml-cpu-x64.dll" = 932_352,
            "ggml-cpu-sse42.dll" = 939_520,
            "ggml-cpu-sandybridge.dll" = 1_316_352,
            "ggml-cpu-ivybridge.dll" = 1_348_096,
            "ggml-cpu-piledriver.dll" = 1_341_440,
            "ggml-cpu-haswell.dll" = 1_466_880,
            "ggml-cpu-skylakex.dll" = 1_688_064,
            "ggml-cpu-cannonlake.dll" = 1_695_232,
            "ggml-cpu-cascadelake.dll" = 1_668_096,
            "ggml-cpu-icelake.dll" = 1_674_752,
            "ggml-cpu-cooperlake.dll" = 1_677_824,
            "ggml-cpu-alderlake.dll" = 1_461_760,
            "ggml-cpu-zen4.dll" = 1_683_968,
            "ggml-cpu-sapphirerapids.dll" = 1_954_304,
            "LICENSE-LLVM-OpenMP" = 19_741,
        ]),
    }];
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod llama_bin {
    use super::*;
    macro_rules! m {
        ($($f:literal => $name:literal = $size:literal),* $(,)?) => {
            &[$(Member { path: concat!("llama-b12464/", $f), name: $name, size: $size }),*]
        };
    }
    pub const SERVER: Option<&str> = Some("llama-server");
    pub const FILES: &[ModelFile] = &[ModelFile {
        name: "llama-b12464-bin-macos-arm64.tar.gz",
        url: llama_url!("llama-b12464-bin-macos-arm64.tar.gz"),
        sha256: "95cb3cf68c5534bebe598c4f95576fcca28444627de2373293512759e3ffa925",
        size: 17_065_398,
        unpack: Unpack::TarGz(m![
            "llama-server" => "llama-server" = 49_984,
            "libllama-server-impl.dylib" => "libllama-server-impl.dylib" = 10_032_264,
            "libllama-common.1.0.0.dylib" => "libllama-common.1.dylib" = 8_224_456,
            "libllama.1.0.0.dylib" => "libllama.1.dylib" = 3_852_064,
            "libmtmd.1.0.0.dylib" => "libmtmd.1.dylib" = 1_948_896,
            "libggml.1.0.0.dylib" => "libggml.1.dylib" = 60_016,
            "libggml-base.1.0.0.dylib" => "libggml-base.1.dylib" = 770_760,
            "libggml-cpu.1.0.0.dylib" => "libggml-cpu.1.dylib" = 959_168,
            "libggml-metal.1.0.0.dylib" => "libggml-metal.1.dylib" = 5_688_296,
            "libggml-blas.1.0.0.dylib" => "libggml-blas.1.dylib" = 58_776,
            "libggml-rpc.1.0.0.dylib" => "libggml-rpc.1.dylib" = 243_488,
            "LICENSE" => "LICENSE" = 1_078,
        ]),
    }];
}

/// Needs the system's `libgomp.so.1` (GCC's OpenMP runtime) and, for the
/// GPU, `libvulkan.so.1`; without a Vulkan driver it runs on the CPU.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod llama_bin {
    use super::*;
    macro_rules! m {
        ($($f:literal => $name:literal = $size:literal),* $(,)?) => {
            &[$(Member { path: concat!("llama-b12464/", $f), name: $name, size: $size }),*]
        };
    }
    pub const SERVER: Option<&str> = Some("llama-server");
    pub const FILES: &[ModelFile] = &[ModelFile {
        name: "llama-b12464-bin-ubuntu-vulkan-x64.tar.gz",
        url: llama_url!("llama-b12464-bin-ubuntu-vulkan-x64.tar.gz"),
        sha256: "78fb7eefb8f022e0f181083e7f868917efc184b38cd9282ffc450c950bbae018",
        size: 36_478_662,
        unpack: Unpack::TarGz(m![
            "llama-server" => "llama-server" = 30_840,
            "libllama-server-impl.so" => "libllama-server-impl.so" = 8_519_704,
            "libllama-common.so.1.0.0" => "libllama-common.so.1" = 7_000_480,
            "libllama.so.1.0.0" => "libllama.so.1" = 5_540_136,
            "libmtmd.so.1.0.0" => "libmtmd.so.1" = 2_671_864,
            "libggml.so.1.0.0" => "libggml.so.1" = 51_040,
            "libggml-base.so.1.0.0" => "libggml-base.so.1" = 937_456,
            "libggml-vulkan.so" => "libggml-vulkan.so" = 41_594_816,
            "libggml-rpc.so" => "libggml-rpc.so" = 328_712,
            "libggml-cpu-x64.so" => "libggml-cpu-x64.so" = 976_392,
            "libggml-cpu-sse42.so" => "libggml-cpu-sse42.so" = 976_272,
            "libggml-cpu-sandybridge.so" => "libggml-cpu-sandybridge.so" = 1_364_536,
            "libggml-cpu-ivybridge.so" => "libggml-cpu-ivybridge.so" = 1_399_368,
            "libggml-cpu-piledriver.so" => "libggml-cpu-piledriver.so" = 1_395_272,
            "libggml-cpu-haswell.so" => "libggml-cpu-haswell.so" = 1_459_656,
            "libggml-cpu-skylakex.so" => "libggml-cpu-skylakex.so" = 1_618_576,
            "libggml-cpu-cannonlake.so" => "libggml-cpu-cannonlake.so" = 1_618_576,
            "libggml-cpu-cascadelake.so" => "libggml-cpu-cascadelake.so" = 1_634_664,
            "libggml-cpu-icelake.so" => "libggml-cpu-icelake.so" = 1_634_664,
            "libggml-cpu-cooperlake.so" => "libggml-cpu-cooperlake.so" = 1_634_736,
            "libggml-cpu-alderlake.so" => "libggml-cpu-alderlake.so" = 1_455_560,
            "libggml-cpu-zen4.so" => "libggml-cpu-zen4.so" = 1_634_736,
            "libggml-cpu-sapphirerapids.so" => "libggml-cpu-sapphirerapids.so" = 1_901_032,
            "LICENSE" => "LICENSE" = 1_078,
        ]),
    }];
}

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_arch = "x86_64")
)))]
mod llama_bin {
    use super::*;
    pub const SERVER: Option<&str> = None;
    pub const FILES: &[ModelFile] = &[];
}

/// File name of llama.cpp's server in [`LLAMA_CPP`]'s folder; `None` on
/// platforms without a build of it.
pub const LLAMA_SERVER: Option<&str> = llama_bin::SERVER;

/// llama.cpp's server for writing-style ratings and reader translations.
pub const LLAMA_CPP: Model = Model {
    id: "llama.cpp-b12464",
    title: "llama.cpp b12464 server (ggml-org)",
    description: "Runs the local AI models for writing-style analysis and reader translation.",
    licence: "MIT (LLVM OpenMP on Windows: Apache-2.0 with LLVM exception)",
    homepage: "https://github.com/ggml-org/llama.cpp",
    files: llama_bin::FILES,
};

/// The language model that rates writing style: Qwen3.5-4B, 4-bit (Q4_K_M)
/// GGUF as converted by Unsloth (Qwen publishes no GGUF of it), pinned to a
/// commit of that repository.
pub const STYLE_LLM: Model = Model {
    id: "qwen3.5-4b-q4km",
    title: "Qwen3.5-4B, Q4_K_M (Alibaba Qwen; GGUF by Unsloth)",
    description: "Rates writing style and reviews Chinese word segmentation locally.",
    licence: "Apache-2.0",
    homepage: "https://huggingface.co/Qwen/Qwen3.5-4B",
    files: &[ModelFile {
        name: "Qwen3.5-4B-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/e87f176479d0855a907a41277aca2f8ee7a09523/Qwen3.5-4B-Q4_K_M.gguf",
        sha256: "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4",
        size: 2_740_937_888,
        unpack: Unpack::Keep,
    }],
};

/// Tencent's official 4-bit GGUF for reader translations.
pub const TRANSLATION_LLM: Model = Model {
    id: "hy-mt3-1.8b-q4km",
    title: "Hy-MT3-1.8B, Q4_K_M (Tencent)",
    description: "Translates text locally in the reader.",
    licence: "Apache-2.0",
    homepage: "https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF",
    files: &[ModelFile {
        name: "Hy-MT3-1.8B-Q4_K_M.gguf",
        url: "https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF/resolve/02969629feae5b30a9c084179517a5de188f8862/Hy-MT3-1.8B-Q4_K_M.gguf",
        sha256: "bae6e591103654ff43ef0de7d1492f6e6df1f955505f6bb2cc52e86fc399a942",
        size: 1_348_432_160,
        unpack: Unpack::Keep,
    }],
};

macro_rules! qwentts_url {
    ($f:literal) => {
        concat!(
            "https://github.com/caocaochan/hanstat/releases/download/qwentts.cpp-2edb35f/",
            $f
        )
    };
}

/// qwentts.cpp's `tts-server` at commit 2edb35f, which runs
/// [`QWEN_TTS_MODEL`] for the reader's local read-aloud voice. Upstream
/// publishes no binaries: hanstat's `.github/workflows/qwentts.yml` builds
/// them (one static executable each: Vulkan on Windows and Linux, Metal on
/// macOS) into a prerelease of this repository. Downloaded only when the
/// user asks for the local voice.
#[cfg(all(windows, target_arch = "x86_64"))]
mod qwentts_bin {
    use super::*;
    pub const SERVER: Option<&str> = Some("tts-server.exe");
    pub const FILES: &[ModelFile] = &[ModelFile {
        name: "qwentts-2edb35f-windows-x64-vulkan.zip",
        url: qwentts_url!("qwentts-2edb35f-windows-x64-vulkan.zip"),
        sha256: "bf9e9785bb8690c00e2426a69926293773e9aab4571d01bd7d603d1beb57cda9",
        size: 14_012_224,
        unpack: Unpack::Zip(&[
            Member {
                path: "tts-server.exe",
                name: "tts-server.exe",
                size: 44_676_608,
            },
            Member {
                path: "LICENSE-qwentts.cpp.txt",
                name: "LICENSE-qwentts.cpp.txt",
                size: 1_087,
            },
            Member {
                path: "LICENSE-ggml.txt",
                name: "LICENSE-ggml.txt",
                size: 1_099,
            },
        ]),
    }];
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod qwentts_bin {
    use super::*;
    pub const SERVER: Option<&str> = Some("tts-server");
    pub const FILES: &[ModelFile] = &[ModelFile {
        name: "qwentts-2edb35f-linux-x86_64-vulkan.tar.gz",
        url: qwentts_url!("qwentts-2edb35f-linux-x86_64-vulkan.tar.gz"),
        sha256: "9b6b4924f94ba46a447319f2a702a5c17de507dc899c51add3576779daeb2a39",
        size: 14_547_505,
        unpack: Unpack::TarGz(&[
            Member {
                path: "tts-server",
                name: "tts-server",
                size: 45_806_272,
            },
            Member {
                path: "LICENSE-qwentts.cpp.txt",
                name: "LICENSE-qwentts.cpp.txt",
                size: 1_087,
            },
            Member {
                path: "LICENSE-ggml.txt",
                name: "LICENSE-ggml.txt",
                size: 1_078,
            },
        ]),
    }];
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod qwentts_bin {
    use super::*;
    pub const SERVER: Option<&str> = Some("tts-server");
    pub const FILES: &[ModelFile] = &[ModelFile {
        name: "qwentts-2edb35f-macos-arm64-metal.tar.gz",
        url: qwentts_url!("qwentts-2edb35f-macos-arm64-metal.tar.gz"),
        sha256: "e6ca70ba1a42e2e402d255bc4ad2394291e438d8233717041378380bb19df80e",
        size: 2_174_181,
        unpack: Unpack::TarGz(&[
            Member {
                path: "tts-server",
                name: "tts-server",
                size: 8_213_384,
            },
            Member {
                path: "LICENSE-qwentts.cpp.txt",
                name: "LICENSE-qwentts.cpp.txt",
                size: 1_087,
            },
            Member {
                path: "LICENSE-ggml.txt",
                name: "LICENSE-ggml.txt",
                size: 1_078,
            },
        ]),
    }];
}

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_arch = "x86_64")
)))]
mod qwentts_bin {
    use super::*;
    pub const SERVER: Option<&str> = None;
    pub const FILES: &[ModelFile] = &[];
}

/// File name of qwentts.cpp's server in [`QWEN_TTS`]'s folder; `None` on
/// platforms without a build of it.
pub const QWEN_TTS_SERVER: Option<&str> = qwentts_bin::SERVER;

macro_rules! nanum_url {
    ($f:literal) => {
        concat!(
            "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/nanummyeongjo/",
            $f
        )
    };
}

/// Nanum Myeongjo, the reader's default font for Korean books: from
/// google/fonts at commit f12cf9d (version 2.032), downloaded when the
/// first Korean book is opened. The reader's font scan looks in its folder.
pub const NANUM_MYEONGJO: Model = Model {
    id: "nanum-myeongjo-2.032",
    title: "Nanum Myeongjo 2.032 (Sandoll Communication, NHN)",
    description: "The default serif font for Korean books in the reader.",
    licence: "OFL-1.1",
    homepage: "https://github.com/google/fonts/tree/main/ofl/nanummyeongjo",
    files: &[
        ModelFile {
            name: "NanumMyeongjo-Regular.ttf",
            url: nanum_url!("NanumMyeongjo-Regular.ttf"),
            sha256: "7ed9e8653a8ed04285d51dc343ffea6eb3d9c73afc27383ea8929ee4ffd03205",
            size: 3_058_408,
            unpack: Unpack::Keep,
        },
        ModelFile {
            name: "NanumMyeongjo-Bold.ttf",
            url: nanum_url!("NanumMyeongjo-Bold.ttf"),
            sha256: "bc9ed8e60d93fe6db054b8fb988481b625f2eef8cb2317ad0e9834681b8fe3f3",
            size: 3_074_720,
            unpack: Unpack::Keep,
        },
        ModelFile {
            name: "NanumMyeongjo-ExtraBold.ttf",
            url: nanum_url!("NanumMyeongjo-ExtraBold.ttf"),
            sha256: "60c0077fce069ba90ae97c0a3679f6eb3712e0ca637bdd0c15b72d335ec46db7",
            size: 3_180_888,
            unpack: Unpack::Keep,
        },
        ModelFile {
            name: "OFL.txt",
            url: nanum_url!("OFL.txt"),
            sha256: "8eb1c1019fe7fe6d0b6e7d7bbbba1d9cbdd969d8c5f26455708f6cfb8a77284c",
            size: 4_497,
            unpack: Unpack::Keep,
        },
    ],
};

pub const GOWUN_BATANG: Model = Model {
    id: "gowun-batang-2.000",
    title: "Gowun Batang 2.000",
    description: "An optional serif font for Korean books in the reader.",
    licence: "OFL-1.1",
    homepage: "https://github.com/google/fonts/tree/main/ofl/gowunbatang",
    files: &[
        ModelFile {
            name: "GowunBatang-Regular.ttf",
            url: "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/gowunbatang/GowunBatang-Regular.ttf",
            sha256: "466c593e7147412e748af4856d5ad14709b5a860bdf62b9c2546f2c5874e9849",
            size: 8_433_296,
            unpack: Unpack::Keep,
        },
        ModelFile {
            name: "GowunBatang-Bold.ttf",
            url: "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/gowunbatang/GowunBatang-Bold.ttf",
            sha256: "dbfcaa646e5831e7478524924f02906f550285a5050699b4e38c9950b3ec4b94",
            size: 8_178_712,
            unpack: Unpack::Keep,
        },
        ModelFile {
            name: "OFL.txt",
            url: "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/gowunbatang/OFL.txt",
            sha256: "49a57cc769fa9affd6eefb9070a61e3d3f6b757c97cafb15848bc6d1c81acc78",
            size: 4_397,
            unpack: Unpack::Keep,
        },
    ],
};

pub const NOTO_SERIF_KR: Model = Model {
    id: "noto-serif-kr-2.003",
    title: "Noto Serif KR 2.003",
    description: "An optional serif font for Korean books in the reader.",
    licence: "OFL-1.1",
    homepage: "https://github.com/google/fonts/tree/main/ofl/notoserifkr",
    files: &[
        ModelFile {
            name: "NotoSerifKR.ttf",
            url: "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/notoserifkr/NotoSerifKR%5Bwght%5D.ttf",
            sha256: "11f8d5de6f1b79195efba3828aaa2ec95c1178f5ae976fb23c8d53250a9938f3",
            size: 23_795_420,
            unpack: Unpack::Keep,
        },
        ModelFile {
            name: "OFL.txt",
            url: "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/notoserifkr/OFL.txt",
            sha256: "5e0da210fb04058a8c0087985d2d456b931c2579811a49655721d3cf0c36b6d6",
            size: 4_350,
            unpack: Unpack::Keep,
        },
    ],
};

pub const HAHMLET: Model = Model {
    id: "hahmlet-1.002",
    title: "Hahmlet 1.002",
    description: "An optional serif font for Korean books in the reader.",
    licence: "OFL-1.1",
    homepage: "https://github.com/google/fonts/tree/main/ofl/hahmlet",
    files: &[
        ModelFile {
            name: "Hahmlet.ttf",
            url: "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/hahmlet/Hahmlet%5Bwght%5D.ttf",
            sha256: "892bffe530255770a7435226154a02f519055ff6bedf64254f37f21d15a59279",
            size: 3_559_144,
            unpack: Unpack::Keep,
        },
        ModelFile {
            name: "OFL.txt",
            url: "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/hahmlet/OFL.txt",
            sha256: "ddadb10d28a303e3ef3b1f7ec55d3027903b9ec566d2f87d3ee03f3c87c91711",
            size: 4_477,
            unpack: Unpack::Keep,
        },
    ],
};

/// RIDI publishes the license for this exact download on the font's home page.
/// The OTF credits RIDI and Sandoll but has no embedded license string.
pub const RIDI_BATANG: Model = Model {
    id: "ridi-batang-1.0.1",
    title: "RIDIBatang 1.0.1 (RIDI & Sandoll)",
    description: "An optional serif font for Korean books in the reader.",
    licence: "OFL-1.1",
    homepage: "https://ridicorp.com/ridibatang/",
    files: &[ModelFile {
        name: "RIDIBatang.otf",
        url: "https://ridicorp.com/wp-content/themes/ridicorp/css/font/RIDIBatang.otf",
        sha256: "f13a49c0815d254ac15e392953a0b056613dec08ceb378e54eeed14c4fda9a54",
        size: 1_453_448,
        unpack: Unpack::Keep,
    }],
};

pub const PRETENDARD: Model = Model {
    id: "pretendard-1.3.9",
    title: "Pretendard 1.3.9",
    description: "An optional sans-serif font for Korean books in the reader.",
    licence: "OFL-1.1",
    homepage: "https://github.com/orioncactus/pretendard/tree/v1.3.9",
    files: &[
        ModelFile {
            name: "PretendardVariable.ttf",
            url: "https://raw.githubusercontent.com/orioncactus/pretendard/v1.3.9/packages/pretendard/dist/public/variable/PretendardVariable.ttf",
            sha256: "3090ccde0442bb347aa7685d9ba8b17436a60682df6e8f92a9a670de14056e22",
            size: 6_739_336,
            unpack: Unpack::Keep,
        },
        ModelFile {
            name: "OFL.txt",
            url: "https://raw.githubusercontent.com/orioncactus/pretendard/v1.3.9/LICENSE",
            sha256: "d31ddd9f2bed32fd7e302a205cf2380ba0de6529152d239ef99cfb6f261bfc04",
            size: 4_418,
            unpack: Unpack::Keep,
        },
    ],
};

pub const QWEN_TTS: Model = Model {
    id: "qwentts.cpp-2edb35f",
    title: "qwentts.cpp 2edb35f tts-server (ServeurpersoCom)",
    description: "Runs the local read-aloud voices in the reader.",
    licence: "MIT",
    homepage: "https://github.com/ServeurpersoCom/qwentts.cpp",
    files: qwentts_bin::FILES,
};

const QWEN_TTS_CODEC_FILE: ModelFile = ModelFile {
    name: "qwen-tokenizer-12hz-Q8_0.gguf",
    url: "https://huggingface.co/Serveurperso/Qwen3-TTS-GGUF/resolve/b7ee2e8c7459c3bea99da23e3d178125a7d1713c/qwen-tokenizer-12hz-Q8_0.gguf",
    sha256: "1883beeed99348fc35e23dd225e9082f93f6f8c109330a33d935baa8acdbfd94",
    size: 291_150_624,
    unpack: Unpack::Keep,
};

/// The local read-aloud voice: Qwen3-TTS 12Hz 1.7B CustomVoice (nine named
/// speakers, style instructions) and its audio tokenizer, both Q8_0 GGUF as
/// converted by qwentts.cpp's author, pinned to a commit. Q8_0 over BF16:
/// on an RTX 5070 (Vulkan) it ran twice as fast (6.5× vs 3.3× real time)
/// in 3.7 instead of 6.6 GB, with no difference the user preferred.
pub const QWEN_TTS_MODEL: Model = Model {
    id: "qwen3-tts-1.7b-customvoice-q8_0",
    title: "Qwen3-TTS 12Hz 1.7B CustomVoice, Q8_0 (Alibaba Qwen; GGUF by Serveurperso)",
    description: "Reads books aloud locally with nine named speakers and style instructions.",
    licence: "Apache-2.0",
    homepage: "https://huggingface.co/Qwen/Qwen3-TTS-12Hz-1.7B-CustomVoice",
    files: &[
        ModelFile {
            name: "qwen-talker-1.7b-customvoice-Q8_0.gguf",
            url: "https://huggingface.co/Serveurperso/Qwen3-TTS-GGUF/resolve/b7ee2e8c7459c3bea99da23e3d178125a7d1713c/qwen-talker-1.7b-customvoice-Q8_0.gguf",
            sha256: "cab2cff67a0a557310febe558dc83076b28ed790e491867eb2751759f4cd89fa",
            size: 2_042_834_304,
            unpack: Unpack::Keep,
        },
        QWEN_TTS_CODEC_FILE,
    ],
};

/// The same tokenizer and cache path, for voices that don't need CustomVoice.
pub const QWEN_TTS_CODEC: Model = Model {
    title: "Qwen3-TTS 12Hz audio tokenizer, Q8_0 (Alibaba Qwen; GGUF by Serveurperso)",
    description: "The shared audio tokenizer used by the local read-aloud voices.",
    files: &[QWEN_TTS_CODEC_FILE],
    ..QWEN_TTS_MODEL
};

/// VoiceDesign makes a sample once; Base uses that reference to read books.
pub const QWEN_TTS_DESIGN: Model = Model {
    id: "qwen3-tts-1.7b-design-base-q8_0",
    title: "Qwen3-TTS 12Hz 1.7B VoiceDesign and Base, Q8_0 (Alibaba Qwen; GGUF by Serveurperso)",
    description: "Creates a local read-aloud voice from a description and uses it for books.",
    licence: "Apache-2.0",
    homepage: "https://huggingface.co/Serveurperso/Qwen3-TTS-GGUF",
    files: &[
        ModelFile {
            name: "qwen-talker-1.7b-voicedesign-Q8_0.gguf",
            url: "https://huggingface.co/Serveurperso/Qwen3-TTS-GGUF/resolve/b7ee2e8c7459c3bea99da23e3d178125a7d1713c/qwen-talker-1.7b-voicedesign-Q8_0.gguf",
            sha256: "575610ab1ddcca4dca6bd9a64bcd859d93bbad8764f9cab24e1dbc0c51f62276",
            size: 2_042_833_824,
            unpack: Unpack::Keep,
        },
        ModelFile {
            name: "qwen-talker-1.7b-base-Q8_0.gguf",
            url: "https://huggingface.co/Serveurperso/Qwen3-TTS-GGUF/resolve/b7ee2e8c7459c3bea99da23e3d178125a7d1713c/qwen-talker-1.7b-base-Q8_0.gguf",
            sha256: "4b9a33a236908dd9435a42f7a396e38038329d053b704342a6413c08544c4fda",
            size: 2_079_448_256,
            unpack: Unpack::Keep,
        },
    ],
};

/// SudachiDict core 20261015 (Works Applications, Apache-2.0; includes UniDic
/// and part of NEologd), the system dictionary of Japanese analysis
/// (`hanstat_analysis::japanese`). From the dictionary's GitHub release,
/// checked against the SHA-256 GitHub reports for the asset.
pub const SUDACHI: Model = Model {
    id: "sudachidict-core-20261015",
    title: "SudachiDict core 20261015",
    description: "Japanese word analysis (Sudachi's dictionary).",
    licence: "Apache-2.0",
    homepage: "https://github.com/WorksApplications/SudachiDict/releases/tag/v20261015",
    files: &[ModelFile {
        name: "sudachi-dictionary-20261015-core.zip",
        url: "https://github.com/WorksApplications/SudachiDict/releases/download/v20261015/sudachi-dictionary-20261015-core.zip",
        sha256: "5cf5cb7f1ea943a988e2fb5d285a9a8b3538861faefa7a2604c2cd18c387f503",
        size: 76_937_904,
        unpack: Unpack::Zip(&[
            Member {
                path: "sudachi-dictionary-20261015/system_core.dic",
                name: "system_core.dic",
                size: 202_236_003,
            },
            Member {
                path: "sudachi-dictionary-20261015/LICENSE-2.0.txt",
                name: "LICENSE-2.0.txt",
                size: 11_358,
            },
            Member {
                path: "sudachi-dictionary-20261015/LEGAL",
                name: "LEGAL",
                size: 6_037,
            },
        ]),
    }],
};

/// Every downloadable model supported on this platform, in display order.
/// Some entries are runtimes or fonts rather than model weights; they share
/// the same verified-download cache and are managed in the same place.
pub fn all() -> Vec<&'static Model> {
    let mut models = vec![&LTP];
    if let Some(kiwi) = KIWI.as_ref() {
        models.push(kiwi);
    }
    models.push(&SUDACHI);
    models.extend([
        &LLAMA_CPP,
        &STYLE_LLM,
        &TRANSLATION_LLM,
        &NANUM_MYEONGJO,
        &GOWUN_BATANG,
        &NOTO_SERIF_KR,
        &HAHMLET,
        &RIDI_BATANG,
        &PRETENDARD,
        &QWEN_TTS,
        &QWEN_TTS_MODEL,
        &QWEN_TTS_CODEC,
        &QWEN_TTS_DESIGN,
    ]);
    models
}

/// Fully downloaded models, with one entry per cache directory.
///
/// CustomVoice and its codec share an ID. CustomVoice comes first, so it is
/// shown when complete; the codec entry represents their folder when only the
/// codec needed by VoiceDesign is installed.
pub fn downloaded() -> Vec<&'static Model> {
    unique_by_id(
        all()
            .into_iter()
            .filter(|model| !model.files.is_empty() && model.is_cached()),
    )
}

fn unique_by_id<'a>(models: impl IntoIterator<Item = &'a Model>) -> Vec<&'a Model> {
    let mut unique: Vec<&Model> = Vec::new();
    for model in models {
        if !unique.iter().any(|other| other.id == model.id) {
            unique.push(model);
        }
    }
    unique
}

/// hanstat's per-user folder for saved settings and the Library
/// (`%LOCALAPPDATA%\hanstat`, on macOS `~/Library/Application Support/hanstat`,
/// on Linux `$XDG_DATA_HOME/hanstat`, normally `~/.local/share/hanstat`; in
/// the Flatpak `~/.var/app/io.github.caocaochan.hanstat/data/hanstat`).
/// Remove the files of models the app no longer uses: CKIP's (removed in
/// 2026.12.07.03 as too slow; LTP segments both scripts now).
pub fn remove_retired() {
    let dir = cache_root().join("ckip-bert-tiny-chinese-ws");
    if dir.is_dir() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

pub fn app_dir() -> PathBuf {
    crate::data_dir::app_dir()
}

/// hanstat's per-user folder for what can be downloaded or made again: the
/// models and the saved analyses. [`app_dir`] on Windows and macOS (and on
/// Linux whenever a custom data folder is configured); otherwise on Linux
/// `$XDG_CACHE_HOME/hanstat`, normally `~/.cache/hanstat`.
pub fn cache_dir() -> PathBuf {
    crate::data_dir::cache_dir()
}

/// An XDG base directory: `var` if it holds an absolute path (the spec says
/// to ignore a relative one), else `~/<fallback>`.
pub(crate) fn xdg_dir(var: &str, fallback: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(fallback)))
}

/// Root cache directory for all models.
pub fn cache_root() -> PathBuf {
    if let Some(d) = std::env::var_os("HANSTAT_MODEL_DIR") {
        return PathBuf::from(d);
    }
    cache_dir().join("models")
}

impl Model {
    pub fn dir(&self) -> PathBuf {
        cache_root().join(self.id)
    }

    pub fn total_size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    /// True if every file is present with the expected size (hash checked on download).
    pub fn is_cached(&self) -> bool {
        self.is_present_at(&self.dir())
    }

    /// Check the installed files in a caller-chosen directory.
    pub fn is_present_at(&self, dir: &Path) -> bool {
        self.files.iter().all(|f| f.is_present(dir))
    }

    /// Delete this model's cache directory. It is downloaded again on next use.
    pub fn delete(&self) -> Result<(), String> {
        self.delete_at(&self.dir())
    }

    /// Delete a caller-chosen model directory without waiting for a download.
    pub fn delete_at(&self, dir: &Path) -> Result<(), String> {
        let _guard = match DOWNLOAD_LOCK.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                return Err(
                    "A model download is in progress. Try again when it has finished.".into(),
                );
            }
        };
        match std::fs::remove_dir_all(dir) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!(
                "Cannot delete {} from {}: {e}",
                self.title,
                dir.display()
            )),
        }
    }

    /// Download any missing files. `progress(done_bytes, total_bytes)`.
    pub fn ensure(&self, progress: &dyn Fn(u64, u64)) -> Result<PathBuf, String> {
        let dir = self.dir();
        self.ensure_at(&dir, progress)?;
        Ok(dir)
    }

    /// Download into a caller-chosen directory, using the same verified archives.
    pub fn ensure_at(&self, dir: &Path, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
        if self.is_present_at(dir) {
            return Ok(());
        }
        // One download at a time per process; re-check after waiting, since
        // another thread may have just finished the same files.
        let _guard = DOWNLOAD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if self.is_present_at(dir) {
            return Ok(());
        }
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
        let total = self.total_size();
        let mut done_before = 0u64;
        for f in self.files {
            if f.is_present(dir) {
                done_before += f.size;
                continue;
            }
            let dest = dir.join(f.name);
            // An archive left by an interrupted unpack was verified before it was renamed.
            if !std::fs::metadata(&dest).is_ok_and(|m| m.len() == f.size) {
                download(f, &dest, &|d| progress(done_before + d, total)).map_err(|e| {
                    format!(
                        "Downloading {} for {} failed: {e}\nURL: {}",
                        f.name, self.title, f.url
                    )
                })?;
            }
            match f.unpack {
                Unpack::Keep => {}
                Unpack::Zip(ms) => {
                    unpack_zip(&dest, dir, ms)
                        .map_err(|e| format!("Unpacking {} failed: {e}", f.name))?;
                    let _ = std::fs::remove_file(&dest);
                }
                Unpack::TarGz(ms) => {
                    unpack_tar_gz(&dest, dir, ms)
                        .map_err(|e| format!("Unpacking {} failed: {e}", f.name))?;
                    let _ = std::fs::remove_file(&dest);
                }
            }
            done_before += f.size;
        }
        progress(total, total);
        Ok(())
    }
}

/// Write one archive member to `dir/m.name` (via a temporary name), checking its size.
fn save_member(mut r: impl Read, dir: &Path, m: &Member) -> Result<(), String> {
    let dest = dir.join(m.name);
    let tmp = dest.with_extension(format!("{}.part", std::process::id()));
    let mut out = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let n = std::io::copy(&mut r, &mut out).map_err(|e| e.to_string())?;
    drop(out);
    if m.size != 0 && n != m.size {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: expected {} bytes, got {n}", m.path, m.size));
    }
    std::fs::rename(&tmp, &dest).or_else(|e| {
        let _ = std::fs::remove_file(&tmp);
        // Another process unpacked the same file first.
        if std::fs::metadata(&dest).is_ok_and(|x| m.size == 0 || x.len() == m.size) {
            Ok(())
        } else {
            Err(e.to_string())
        }
    })
}

fn unpack_zip(archive: &Path, dir: &Path, members: &[Member]) -> Result<(), String> {
    let f = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    for m in members {
        let entry = z.by_name(m.path).map_err(|e| format!("{}: {e}", m.path))?;
        save_member(entry, dir, m)?;
    }
    Ok(())
}

fn unpack_tar_gz(archive: &Path, dir: &Path, members: &[Member]) -> Result<(), String> {
    let f = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(std::io::BufReader::new(f)));
    let mut found = vec![false; members.len()];
    for entry in tar.entries().map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path().map_err(|e| e.to_string())?;
        let path = path.to_string_lossy().replace('\\', "/");
        let path = path.trim_start_matches("./");
        if let Some(i) = members.iter().position(|m| m.path == path) {
            save_member(entry, dir, &members[i])?;
            found[i] = true;
        }
    }
    match members.iter().zip(&found).find(|(_, f)| !**f) {
        Some((m, _)) => Err(format!("{} is missing from the archive", m.path)),
        None => Ok(()),
    }
}

static DOWNLOAD_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn download(f: &ModelFile, dest: &std::path::Path, progress: &dyn Fn(u64)) -> Result<(), String> {
    if f.sha256.is_empty() {
        return Err("no checksum known for this file".to_owned());
    }
    let mut resp = ureq::get(f.url)
        .header("User-Agent", concat!("hanstat/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| e.to_string())?;
    // Per-process temp name so concurrent processes never share a partial file.
    let tmp = dest.with_extension(format!("{}.part", std::process::id()));
    let mut out = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let mut reader = resp.body_mut().as_reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut n_total = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        n_total += n as u64;
        progress(n_total);
    }
    out.flush().map_err(|e| e.to_string())?;
    drop(out);
    let got: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if got != f.sha256 {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!(
            "checksum mismatch (expected {}, got {got}, {n_total} bytes)",
            f.sha256
        ));
    }
    match std::fs::rename(&tmp, dest) {
        Ok(()) => Ok(()),
        // Another process finished the same verified file first: that's fine.
        Err(_) if std::fs::metadata(dest).is_ok_and(|m| m.len() == f.size) => {
            let _ = std::fs::remove_file(&tmp);
            Ok(())
        }
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_model() -> Model {
        Model {
            id: "test-model",
            title: "Test model",
            description: "Used to test model deletion.",
            licence: "MIT",
            homepage: "https://example.com",
            files: &[ModelFile {
                name: "weights.bin",
                url: "",
                sha256: "",
                size: 4,
                unpack: Unpack::Keep,
            }],
        }
    }

    #[test]
    fn catalog_describes_every_model_and_prefers_customvoice_to_its_codec_alias() {
        for model in all() {
            assert!(!model.id.is_empty());
            assert!(!model.title.is_empty());
            assert!(!model.description.is_empty(), "{}", model.id);
        }
        assert_eq!(QWEN_TTS_MODEL.id, QWEN_TTS_CODEC.id);
        let shared = unique_by_id([&QWEN_TTS_MODEL, &QWEN_TTS_CODEC]);
        assert_eq!(shared.len(), 1);
        assert_eq!(shared[0].title, QWEN_TTS_MODEL.title);
        let codec_only = unique_by_id([&QWEN_TTS_CODEC]);
        assert_eq!(codec_only[0].title, QWEN_TTS_CODEC.title);
    }

    #[test]
    fn delete_removes_only_the_selected_model_and_is_idempotent() {
        let temp = tempfile::tempdir().unwrap();
        let selected = temp.path().join("selected");
        let other = temp.path().join("other");
        std::fs::create_dir_all(selected.join("nested")).unwrap();
        std::fs::create_dir(&other).unwrap();
        std::fs::write(selected.join("weights.bin"), b"data").unwrap();
        std::fs::write(selected.join("nested/partial.download"), b"partial").unwrap();
        std::fs::write(other.join("weights.bin"), b"keep").unwrap();

        let model = test_model();
        assert!(model.is_present_at(&selected));
        model.delete_at(&selected).unwrap();
        assert!(!selected.exists());
        assert_eq!(std::fs::read(other.join("weights.bin")).unwrap(), b"keep");
        model.delete_at(&selected).unwrap();
    }
}
