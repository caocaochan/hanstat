//! Segmentation models are not bundled (their licences differ from this
//! project's). They are downloaded on first use from their official Hugging
//! Face repositories or GitHub releases, pinned to an exact commit or release
//! and verified by SHA-256, then cached in `models` in [`cache_dir`]
//! (`%LOCALAPPDATA%\hanstat\models`; override: `HANSTAT_MODEL_DIR`).

use hanstat_media::models as core_models;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub use hanstat_media::models::{
    FONT_DOWNLOADS, FontDownloadSpec, KIWI_WEIGHTS, Member, ModelFile, Unpack,
};

/// Desktop wrapper over [`hanstat_media::models::Model`] with local cache
/// & download methods (`dir`, `is_cached`, `ensure`, `delete`).
#[derive(Clone, Copy, Debug)]
pub struct Model(pub core_models::Model);

impl std::ops::Deref for Model {
    type Target = core_models::Model;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

pub const LTP: Model = Model(core_models::LTP);
pub const SUDACHI: Model = Model(core_models::SUDACHI);
pub const LXGW_WENKAI_SCREEN: Model = Model(core_models::LXGW_WENKAI_SCREEN.model);
pub const LXGW_WENKAI_TC: Model = Model(core_models::LXGW_WENKAI_TC.model);
pub const LXGW_NEO_ZHISONG: Model = Model(core_models::LXGW_NEO_ZHISONG.model);
pub const LXGW_NEO_XIHEI: Model = Model(core_models::LXGW_NEO_XIHEI.model);
pub const JF_OPENHUNINN: Model = Model(core_models::JF_OPENHUNINN.model);
pub const NANUM_MYEONGJO: Model = Model(core_models::NANUM_MYEONGJO.model);
pub const GOWUN_BATANG: Model = Model(core_models::GOWUN_BATANG.model);
pub const NOTO_SERIF_KR: Model = Model(core_models::NOTO_SERIF_KR.model);
pub const HAHMLET: Model = Model(core_models::HAHMLET.model);
pub const RIDI_BATANG: Model = Model(core_models::RIDI_BATANG.model);
pub const PRETENDARD: Model = Model(core_models::PRETENDARD.model);
pub const GOWUN_DODUM: Model = Model(core_models::GOWUN_DODUM.model);
pub const NOTO_SANS_KR: Model = Model(core_models::NOTO_SANS_KR.model);
pub const KLEE_ONE: Model = Model(core_models::KLEE_ONE.model);
pub const SHIPPORI_MINCHO: Model = Model(core_models::SHIPPORI_MINCHO.model);
pub const BIZ_UDMINCHO: Model = Model(core_models::BIZ_UDMINCHO.model);
pub const ZEN_OLD_MINCHO: Model = Model(core_models::ZEN_OLD_MINCHO.model);
pub const NOTO_SERIF_JP: Model = Model(core_models::NOTO_SERIF_JP.model);
pub const ZEN_MARU_GOTHIC: Model = Model(core_models::ZEN_MARU_GOTHIC.model);
pub const LITERATA: Model = Model(core_models::LITERATA.model);
pub const EB_GARAMOND: Model = Model(core_models::EB_GARAMOND.model);
pub const SOURCE_SERIF_4: Model = Model(core_models::SOURCE_SERIF_4.model);
pub const LORA: Model = Model(core_models::LORA.model);
pub const AMARON: Model = Model(core_models::AMARON.model);
pub const LIBRON: Model = Model(core_models::LIBRON.model);
pub const SOURCE_SANS_3: Model = Model(core_models::SOURCE_SANS_3.model);
pub const ATKINSON_HYPERLEGIBLE_NEXT: Model = Model(core_models::ATKINSON_HYPERLEGIBLE_NEXT.model);

macro_rules! kiwi_url {
    ($name:literal) => {
        concat!(
            "https://github.com/bab2min/Kiwi/releases/download/v0.26.0/",
            $name
        )
    };
}

#[cfg(all(windows, target_arch = "x86_64"))]
const KIWI_RUNTIME: Option<ModelFile> = Some(ModelFile {
    name: "kiwi_win_x64_v0.26.0.zip",
    url: kiwi_url!("kiwi_win_x64_v0.26.0.zip"),
    sha256: "095654128146be7a997c199af3bbcc3bb879702aab34d07107d5552b5f496e13",
    size: 39_523_215,
    unpack: Unpack::Zip(&[Member {
        path: "lib/kiwi.dll",
        name: "kiwi.dll",
        size: 24_366_080,
    }]),
});

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const KIWI_RUNTIME: Option<ModelFile> = Some(ModelFile {
    name: "kiwi_lnx_x86_64_v0.26.0.tgz",
    url: kiwi_url!("kiwi_lnx_x86_64_v0.26.0.tgz"),
    sha256: "d574c5ec556e9a3d9cb7bd2986ddcbc5583298a9fbc64e49341d8f288a132e57",
    size: 76_646_446,
    unpack: Unpack::TarGz(&[Member {
        path: "lib/libkiwi.so.0.26.0",
        name: "libkiwi.so",
        size: 60_160_760,
    }]),
});

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const KIWI_RUNTIME: Option<ModelFile> = Some(ModelFile {
    name: "kiwi_mac_arm64_v0.26.0.tgz",
    url: kiwi_url!("kiwi_mac_arm64_v0.26.0.tgz"),
    sha256: "d03574b4cbadb65e60fa9937df2b276d5af71645e55c985d336ca40c5efb9d96",
    size: 43_110_335,
    unpack: Unpack::TarGz(&[Member {
        path: "lib/libkiwi.0.26.0.dylib",
        name: "libkiwi.dylib",
        size: 29_564_128,
    }]),
});

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
const KIWI_RUNTIME: Option<ModelFile> = None;

pub const KIWI: Option<Model> = match KIWI_RUNTIME {
    Some(runtime) => Some(Model(core_models::Model {
        id: "kiwi-cong-0.26.0",
        title: "Kiwi CoNg 0.26.0",
        description: "Korean word segmentation for analysis and read-aloud.",
        licence: "Apache-2.0",
        homepage: "https://github.com/bab2min/Kiwi/releases/tag/v0.26.0",
        files: &[runtime, KIWI_WEIGHTS],
    })),
    None => None,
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
pub const LLAMA_CPP: Model = Model(core_models::Model {
    id: "llama.cpp-b12464",
    title: "llama.cpp b12464 server (ggml-org)",
    description: "Runs the local AI models for writing-style analysis and reader translation.",
    licence: "MIT (LLVM OpenMP on Windows: Apache-2.0 with LLVM exception)",
    homepage: "https://github.com/ggml-org/llama.cpp",
    files: llama_bin::FILES,
});

/// The language model that rates writing style: Qwen3.5-4B, 4-bit (Q4_K_M)
/// GGUF as converted by Unsloth (Qwen publishes no GGUF of it), pinned to a
/// commit of that repository.
pub const STYLE_LLM: Model = Model(core_models::Model {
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
});

/// Tencent's official 4-bit GGUF for reader translations.
pub const TRANSLATION_LLM: Model = Model(core_models::Model {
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
});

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

pub const QWEN_TTS: Model = Model(core_models::Model {
    id: "qwentts.cpp-2edb35f",
    title: "qwentts.cpp 2edb35f tts-server (ServeurpersoCom)",
    description: "Runs the local read-aloud voices in the reader.",
    licence: "MIT",
    homepage: "https://github.com/ServeurpersoCom/qwentts.cpp",
    files: qwentts_bin::FILES,
});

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
pub const QWEN_TTS_MODEL: Model = Model(core_models::Model {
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
});

/// The same tokenizer and cache path, for voices that don't need CustomVoice.
pub const QWEN_TTS_CODEC: Model = Model(core_models::Model {
    title: "Qwen3-TTS 12Hz audio tokenizer, Q8_0 (Alibaba Qwen; GGUF by Serveurperso)",
    description: "The shared audio tokenizer used by the local read-aloud voices.",
    files: &[QWEN_TTS_CODEC_FILE],
    ..QWEN_TTS_MODEL.0
});

/// VoiceDesign makes a sample once; Base uses that reference to read books.
pub const QWEN_TTS_DESIGN: Model = Model(core_models::Model {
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
});

/// ONNX Runtime and Chrome Screen AI, the libraries comics are read with
/// ([`crate::ocr`]). ONNX Runtime 1.22 is what `ppocr`'s `ort` was made for.
/// On Windows it comes from Microsoft's Python package: the same build with
/// DirectML beside it, a tenth of the NuGet packages' size.
#[cfg(all(windows, target_arch = "x86_64"))]
mod ocr_bin {
    use super::{Member, ModelFile, Unpack};
    pub const RUNTIME: &[ModelFile] = &[ModelFile {
        name: "onnxruntime_directml-1.22.0-cp313-cp313-win_amd64.whl",
        url: "https://files.pythonhosted.org/packages/c5/98/373529d796b7ff02f1c1536c6e182460a0d0a1c4979a438434f95d63f8ee/onnxruntime_directml-1.22.0-cp313-cp313-win_amd64.whl",
        sha256: "35cde5043450cab642ac71a1ec7bded58e5ed5dcc867930a179cc48a501af235",
        size: 24_435_256,
        unpack: Unpack::Zip(&[
            Member {
                path: "onnxruntime/capi/onnxruntime.dll",
                name: "onnxruntime.dll",
                size: 20_295_712,
            },
            Member {
                path: "onnxruntime/capi/DirectML.dll",
                name: "DirectML.dll",
                size: 18_527_816,
            },
        ]),
    }];
    /// Google's package server names packages by their SHA-256.
    pub const SCREEN_AI: &[ModelFile] = &[ModelFile {
        name: "screen-ai.zip",
        url: "https://chrome-infra-packages.appspot.com/dl/chromium/third_party/screen-ai/windows-amd64/+/version:153.07",
        sha256: "6e486dcce0225033cbf22354e89426c1f3f5a0e0110a324cde0472980892e724",
        size: 76_721_301,
        unpack: Unpack::ZipFolder {
            folder: "resources/",
            check: &[Member {
                path: "resources/chrome_screen_ai.dll",
                name: "chrome_screen_ai.dll",
                size: 46_621_336,
            }],
        },
    }];
}
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod ocr_bin {
    use super::{Member, ModelFile, Unpack};
    pub const RUNTIME: &[ModelFile] = &[ModelFile {
        name: "onnxruntime-linux-x64-1.22.0.tgz",
        url: "https://github.com/microsoft/onnxruntime/releases/download/v1.22.0/onnxruntime-linux-x64-1.22.0.tgz",
        sha256: "8344d55f93d5bc5021ce342db50f62079daf39aaafb5d311a451846228be49b3",
        size: 7_798_730,
        unpack: Unpack::TarGz(&[Member {
            path: "onnxruntime-linux-x64-1.22.0/lib/libonnxruntime.so.1.22.0",
            name: "libonnxruntime.so",
            size: 21_042_416,
        }]),
    }];
    /// Google's package server names packages by their SHA-256.
    pub const SCREEN_AI: &[ModelFile] = &[ModelFile {
        name: "screen-ai.zip",
        url: "https://chrome-infra-packages.appspot.com/dl/chromium/third_party/screen-ai/linux/+/version:153.07",
        sha256: "dd835442283554b7af65cfce991525373f8db2769c58ce7d6a61a504668cd253",
        size: 78_476_584,
        unpack: Unpack::ZipFolder {
            folder: "resources/",
            check: &[Member {
                path: "resources/libchromescreenai.so",
                name: "libchromescreenai.so",
                size: 50_744_792,
            }],
        },
    }];
}
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod ocr_bin {
    use super::{Member, ModelFile, Unpack};
    pub const RUNTIME: &[ModelFile] = &[ModelFile {
        name: "onnxruntime-osx-arm64-1.22.0.tgz",
        url: "https://github.com/microsoft/onnxruntime/releases/download/v1.22.0/onnxruntime-osx-arm64-1.22.0.tgz",
        sha256: "cab6dcbd77e7ec775390e7b73a8939d45fec3379b017c7cb74f5b204c1a1cc07",
        size: 25_943_843,
        unpack: Unpack::TarGz(&[Member {
            path: "onnxruntime-osx-arm64-1.22.0/lib/libonnxruntime.1.22.0.dylib",
            name: "libonnxruntime.dylib",
            size: 33_481_272,
        }]),
    }];
    /// Google's package server names packages by their SHA-256.
    pub const SCREEN_AI: &[ModelFile] = &[ModelFile {
        name: "screen-ai.zip",
        url: "https://chrome-infra-packages.appspot.com/dl/chromium/third_party/screen-ai/mac-arm64/+/version:153.07",
        sha256: "23739d43889e7772066aab5699b6dce7fce2640135bcb67470f0c8e4c0773f33",
        size: 78_164_700,
        unpack: Unpack::ZipFolder {
            folder: "resources/",
            check: &[Member {
                path: "resources/libchromescreenai.so",
                name: "libchromescreenai.so",
                size: 56_207_168,
            }],
        },
    }];
}
#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
mod ocr_bin {
    use super::ModelFile;
    pub const RUNTIME: &[ModelFile] = &[];
    pub const SCREEN_AI: &[ModelFile] = &[];
}

pub const PP_OCR: Model = Model(core_models::PP_OCR);
pub const PP_OCR_KOREAN: Model = Model(core_models::PP_OCR_KOREAN);
pub const PP_OCR_MANGA: Model = Model(core_models::PP_OCR_MANGA);

/// No files: not available on this platform.
pub const ONNX_RUNTIME: Model = Model(core_models::Model {
    id: "onnxruntime-1.22.0",
    title: "ONNX Runtime 1.22",
    description: "Runs PP-OCR on the graphics card or the processor.",
    licence: "MIT",
    homepage: "https://github.com/microsoft/onnxruntime",
    files: ocr_bin::RUNTIME,
});

/// Closed and without a licence to pass it on, so 夜读 never hosts or bundles
/// it: the user fetches it from Google. No files: not available here.
pub const SCREEN_AI: Model = Model(core_models::Model {
    id: "screen-ai-153.07",
    title: "Chrome Screen AI",
    description: "Google's text recognition for comics, downloaded from Google. Runs offline and sends nothing.",
    licence: "Closed source, © Google",
    homepage: "https://chromium.googlesource.com/chromium/src/+/main/services/screen_ai/",
    files: ocr_bin::SCREEN_AI,
});

/// Whether the comics' helper process has `model`'s files open.
pub fn is_ocr(model: &Model) -> bool {
    [
        &PP_OCR,
        &PP_OCR_MANGA,
        &PP_OCR_KOREAN,
        &ONNX_RUNTIME,
        &SCREEN_AI,
    ]
    .iter()
    .any(|m| m.id == model.id)
}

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
        &LXGW_WENKAI_SCREEN,
        &LXGW_WENKAI_TC,
        &LXGW_NEO_ZHISONG,
        &LXGW_NEO_XIHEI,
        &JF_OPENHUNINN,
        &KLEE_ONE,
        &SHIPPORI_MINCHO,
        &BIZ_UDMINCHO,
        &ZEN_OLD_MINCHO,
        &NOTO_SERIF_JP,
        &ZEN_MARU_GOTHIC,
        &NANUM_MYEONGJO,
        &GOWUN_BATANG,
        &NOTO_SERIF_KR,
        &HAHMLET,
        &RIDI_BATANG,
        &PRETENDARD,
        &GOWUN_DODUM,
        &NOTO_SANS_KR,
        &LITERATA,
        &EB_GARAMOND,
        &SOURCE_SERIF_4,
        &LORA,
        &AMARON,
        &LIBRON,
        &SOURCE_SANS_3,
        &ATKINSON_HYPERLEGIBLE_NEXT,
        &QWEN_TTS,
        &QWEN_TTS_MODEL,
        &QWEN_TTS_CODEC,
        &QWEN_TTS_DESIGN,
    ]);
    models.extend(
        [
            &PP_OCR,
            &PP_OCR_MANGA,
            &PP_OCR_KOREAN,
            &ONNX_RUNTIME,
            &SCREEN_AI,
        ]
        .into_iter()
        .filter(|m| !m.files.is_empty()),
    );
    models
}

/// The downloadable analysis model for `lang`, if one exists (`None` for European
/// languages whose analysers are built in).
pub fn analysis_model_for(lang: hanstat_reading_core::lang::Lang) -> Option<&'static Model> {
    use hanstat_reading_core::lang::Lang;
    match lang {
        Lang::Zh => Some(&LTP),
        Lang::Ko => KIWI.as_ref(),
        Lang::Ja => Some(&SUDACHI),
        l if l.is_latin() => None,
        _ => None,
    }
}

/// Look up any desktop model or downloadable font by its canonical `id`.
pub fn by_id(id: &str) -> Option<&'static Model> {
    all().into_iter().find(|m| m.id == id)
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

/// Remove the files of models the app no longer uses: CKIP's (removed in
/// 2026.12.07.03 as too slow; LTP segments both scripts now).
pub fn remove_retired() {
    let dir = cache_root().join("ckip-bert-tiny-chinese-ws");
    if dir.is_dir() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The models of earlier Kiwis under `root`, which this version cannot use.
fn older_kiwi(root: &Path) -> Vec<PathBuf> {
    let Some(kiwi) = KIWI.as_ref() else {
        return Vec::new();
    };
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.starts_with("kiwi-cong-") && name != kiwi.id
        })
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect()
}

/// Kiwi, if an earlier version is installed and this one is not. The app then
/// downloads it by itself.
pub fn outdated_kiwi() -> Option<&'static Model> {
    KIWI.as_ref()
        .filter(|m| !m.is_cached() && !older_kiwi(&cache_root()).is_empty())
}

/// Remove earlier Kiwis once this version is installed.
pub fn remove_older_kiwi() {
    if KIWI.as_ref().is_some_and(|m| m.is_cached()) {
        for dir in older_kiwi(&cache_root()) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// hanstat's per-user folder for saved settings and the Library
/// (`%LOCALAPPDATA%\hanstat`, on macOS `~/Library/Application Support/hanstat`,
/// on Linux `$XDG_DATA_HOME/hanstat`, normally `~/.local/share/hanstat`; in
/// the Flatpak `~/.var/app/io.github.caocaochan.hanstat/data/hanstat`).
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
        self.total_bytes()
    }

    /// True if every file is present with the expected size (hash checked on download).
    pub fn is_cached(&self) -> bool {
        self.is_present_at(&self.dir())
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
                Unpack::ZipFolder { folder, .. } => {
                    core_models::unpack_zip_folder(&dest, dir, folder)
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

fn unpack_zip(archive: &Path, dir: &Path, members: &[Member]) -> Result<(), String> {
    core_models::unpack_zip_members(archive, dir, members)
}

fn unpack_tar_gz(archive: &Path, dir: &Path, members: &[Member]) -> Result<(), String> {
    core_models::unpack_tar_gz_members(archive, dir, members)
}

static DOWNLOAD_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn download(f: &ModelFile, dest: &std::path::Path, progress: &dyn Fn(u64)) -> Result<(), String> {
    if f.sha256.is_empty() {
        return Err("no checksum known for this file".to_owned());
    }
    let mut resp = ureq::get(f.url)
        .header("User-Agent", concat!("Yedu/", env!("CARGO_PKG_VERSION")))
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
        Model(core_models::Model {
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
        })
    }

    #[test]
    fn only_other_versions_of_kiwi_are_older() {
        let Some(kiwi) = KIWI.as_ref() else { return };
        let root = std::env::temp_dir().join(format!("yedu-older-kiwi-{}", std::process::id()));
        for name in ["kiwi-cong-0.24.1", kiwi.id, "kiwi-v0.24.1", "ltp-legacy"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        assert_eq!(older_kiwi(&root), [root.join("kiwi-cong-0.24.1")]);
        std::fs::remove_dir_all(&root).unwrap();
        assert!(older_kiwi(&root).is_empty());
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

    #[test]
    fn all_includes_every_curated_font_including_latin_and_analysis_models_match() {
        use hanstat_reading_core::lang::Lang;
        let catalog = all();
        for spec in FONT_DOWNLOADS {
            assert!(
                catalog.iter().any(|m| m.id == spec.model.id),
                "desktop models::all() missing font {}",
                spec.model.id
            );
        }
        assert!(analysis_model_for(Lang::Zh).is_some());
        assert!(analysis_model_for(Lang::Ja).is_some());
        assert!(analysis_model_for(Lang::En).is_none());
        assert!(analysis_model_for(Lang::De).is_none());
        assert!(analysis_model_for(Lang::Fr).is_none());
        assert!(analysis_model_for(Lang::Es).is_none());
    }
}
