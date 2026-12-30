//! Canonical pinned download specs and pure archive unpacking for shared
//! models (LTP, Kiwi CoNg, SudachiDict) and downloadable reader fonts
//! (5 Chinese + 6 Japanese + 8 Korean).
//!
//! No HTTP dependency lives here: desktop (`src/models.rs`) and Android
//! (`LtpModelStore.kt`, `SudachiModelStore.kt`, `KiwiModelStore.kt`,
//! `ReaderFonts.kt`) download bytes with their platform HTTP clients and verify
//! / unpack against this single source of truth.

use sha2::{Digest, Sha256};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// One file pulled out of a downloaded archive.
#[derive(Clone, Copy, Debug)]
pub struct Member {
    /// Exact path inside the archive.
    pub path: &'static str,
    /// File name written into the model folder (no subdirectories).
    pub name: &'static str,
    /// Uncompressed size in bytes.
    pub size: u64,
}

#[derive(Clone, Copy, Debug)]
pub enum Unpack {
    /// Keep the downloaded file as-is under [`ModelFile::name`].
    Keep,
    /// Extract these members from a `.zip` archive.
    Zip(&'static [Member]),
    /// Extract these members from a `.tar.gz` / `.tgz` archive.
    TarGz(&'static [Member]),
    /// Extract everything under `folder` of a `.zip` archive, keeping its
    /// folders. `check` are a few of its files (by the name they get), looked
    /// at to tell whether the download is still there.
    ZipFolder {
        folder: &'static str,
        check: &'static [Member],
    },
}

/// Written last by [`Unpack::ZipFolder`]: without it the folder is incomplete.
const FOLDER_DONE: &str = ".complete";

/// One pinned download file (verified by SHA-256 and exact byte length).
#[derive(Clone, Copy, Debug)]
pub struct ModelFile {
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
    pub unpack: Unpack,
}

/// A downloadable model/runtime/font bundle.
#[derive(Clone, Copy, Debug)]
pub struct Model {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub licence: &'static str,
    pub homepage: &'static str,
    pub files: &'static [ModelFile],
}

/// PP-OCRv6 small, for comics: finds and reads text in every language but
/// Korean and Japanese. The file names are `hanstat_ocr::pp`'s.
pub const PP_OCR: Model = Model {
    id: "pp-ocrv6-small",
    title: "PP-OCRv6",
    description: "Reads the text in comics. Runs on this device.",
    licence: "Apache-2.0",
    homepage: "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx",
    files: &[
        ModelFile {
            name: "det.onnx",
            url: "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_det_onnx/resolve/28fe5895c24fd108c19eb3e8479f4ab385fbfc62/inference.onnx",
            sha256: "d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e",
            size: 9_880_512,
            unpack: Unpack::Keep,
        },
        ModelFile {
            name: "rec.onnx",
            url: "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/inference.onnx",
            sha256: "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634",
            size: 21_159_378,
            unpack: Unpack::Keep,
        },
        ModelFile {
            name: "rec.yml",
            url: "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/inference.yml",
            sha256: "ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1",
            size: 150_579,
            unpack: Unpack::Keep,
        },
    ],
};

/// Japanese comics: PP-OCRv6's own small models, trained on manga. Finds and
/// reads text without [`PP_OCR`] (results: `docs/comics-plan.md`, before C8).
pub const PP_OCR_MANGA: Model = Model {
    id: "pp-ocrv6-manga-0.3",
    title: "PP-OCRv6 Manga",
    description: "Reads Japanese comics. By Kellenok, trained with the Manga109-s data set.",
    licence: "Apache-2.0",
    homepage: "https://huggingface.co/Kellenok/PP-OCRv6_manga",
    files: &[
        ModelFile {
            name: "det.onnx",
            url: "https://huggingface.co/Kellenok/PP-OCRv6_manga/resolve/d65838996a00ef6b1c73ca3a700d7a8c5fbbef8a/det/manga_det.onnx",
            sha256: "97c434ae8deaad83513fb132b605d5085a3af8ffac2cb15e2aa096815c206172",
            size: 1_816_958,
            unpack: Unpack::Keep,
        },
        ModelFile {
            name: "rec.onnx",
            url: "https://huggingface.co/Kellenok/PP-OCRv6_manga/resolve/d65838996a00ef6b1c73ca3a700d7a8c5fbbef8a/rec/manga_rec.onnx",
            sha256: "5288bd221a9a047c6b7d1ff56bb98de8c875fb613df98ebe8754946448bda540",
            size: 21_334_702,
            unpack: Unpack::Keep,
        },
        ModelFile {
            name: "rec.txt",
            url: "https://huggingface.co/Kellenok/PP-OCRv6_manga/resolve/d65838996a00ef6b1c73ca3a700d7a8c5fbbef8a/ppocrv6_dict.txt",
            sha256: "4f0f8971ecb95e3a4d278985d6eaac154413e81fda0b4c941db17389580e9e9b",
            size: 76_327,
            unpack: Unpack::Keep,
        },
    ],
};

/// Korean for [`PP_OCR`], which has no Hangul; it still finds the text.
pub const PP_OCR_KOREAN: Model = Model {
    id: "pp-ocrv5-korean",
    title: "PP-OCRv5 Korean",
    description: "Korean text in comics, together with PP-OCRv6.",
    licence: "Apache-2.0",
    homepage: "https://huggingface.co/PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx",
    files: &[
        ModelFile {
            name: "rec.onnx",
            url: "https://huggingface.co/PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx/resolve/5c6f574b8e2230adf4287b33e736d71b9fabd28e/inference.onnx",
            sha256: "92f0b7785e64fc9090106a241cf4c1eb97472824558272751b88a2a4476d3a08",
            size: 13_418_787,
            unpack: Unpack::Keep,
        },
        ModelFile {
            name: "rec.yml",
            url: "https://huggingface.co/PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx/resolve/5c6f574b8e2230adf4287b33e736d71b9fabd28e/inference.yml",
            sha256: "f757fa1c40e99edcf27e9cce879b93eb2a51fa46f5ef39095689b8c37dd75998",
            size: 96_039,
            unpack: Unpack::Keep,
        },
    ],
};

/// Metadata for a downloadable reader font (5 Chinese + 6 Japanese + 8 Korean).
#[derive(Clone, Copy, Debug)]
pub struct FontDownloadSpec {
    pub model: Model,
    pub family: &'static str,
    pub label: &'static str,
    pub lang: hanstat_reading_core::lang::Lang,
    pub serif: bool,
    pub note: &'static str,
    pub sample: &'static str,
}

const GF: &str =
    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/";
pub const SAMPLE_SC: &str = "夜深了，还想再读一页。";
pub const SAMPLE_TC: &str = "夜深了，還想再讀一頁。";
pub const SAMPLE_KO: &str = "밤이 깊었지만 한 페이지만 더.";
pub const SAMPLE_JA: &str = "夜が更けても、もう一ページだけ。";

macro_rules! kiwi_url {
    ($name:literal) => {
        concat!(
            "https://github.com/bab2min/Kiwi/releases/download/v0.26.0/",
            $name
        )
    };
}

macro_rules! kiwi_weights {
    ($($name:literal = $size:literal),+ $(,)?) => {
        ModelFile {
            name: "kiwi_model_v0.26.0_base.tgz",
            url: kiwi_url!("kiwi_model_v0.26.0_base.tgz"),
            sha256: "544210d3570ab29d7de1bc9b0f386a7bc1858c795a7ae0db7b0000671aabe198",
            size: 98_444_456,
            unpack: Unpack::TarGz(&[$(Member {
                path: concat!("models/cong/base/", $name),
                name: $name,
                size: $size,
            }),+]),
        }
    };
}

pub const KIWI_WEIGHTS: ModelFile = kiwi_weights! {
    "sj.morph" = 8_682_238,
    "contraction.dict" = 521,
    "default.dict" = 3_090_551,
    "dialect.dict" = 644,
    "multi.dict" = 12_064_440,
    "typo.dict" = 395,
    "combiningRule.txt" = 3732,
    "cong.mdl" = 92_814_558,
    "extract.mdl" = 17_370,
    "nounchr.mdl" = 9_734_234,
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

pub const LXGW_WENKAI_SCREEN: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "lxgw-wenkai-screen-1.530",
        title: "LXGW WenKai Screen 1.530 (霞鹜文楷 屏幕阅读版)",
        description: "Kai (楷) style Chinese font thickened for reading on screens.",
        licence: "OFL-1.1",
        homepage: "https://github.com/lxgw/LxgwWenKai-Screen",
        files: &[ModelFile {
            name: "LXGWWenKaiScreen.ttf",
            url: "https://github.com/lxgw/LxgwWenKai-Screen/releases/download/v1.530/LXGWWenKaiScreen.ttf",
            sha256: "abd13364163e3cd84372b333f2fdcee9efb848634668f1c0ce5788dcd059ee61",
            size: 26_095_590,
            unpack: Unpack::Keep,
        }],
    },
    family: "LXGW WenKai Screen",
    label: "LXGW WenKai Screen · 霞鹜文楷 屏幕阅读版",
    lang: hanstat_reading_core::lang::Lang::Zh,
    serif: true,
    note: "Kai (楷) style, thickened for reading on screens",
    sample: SAMPLE_SC,
};

pub const LXGW_WENKAI_TC: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "lxgw-wenkai-tc-1.530",
        title: "LXGW WenKai TC 1.530 (霞鶩文楷 TC)",
        description: "Kai (楷) style Chinese font with Traditional character forms.",
        licence: "OFL-1.1",
        homepage: "https://github.com/lxgw/LxgwWenkaiTC",
        files: &[
            ModelFile {
                name: "LXGWWenKaiTC-Regular.ttf",
                url: "https://github.com/lxgw/LxgwWenkaiTC/releases/download/v1.530/LXGWWenKaiTC-Regular.ttf",
                sha256: "6662480a3f95b4a90c80b189c679617a48adce3a505118a6af63ce5a482b83fa",
                size: 15_341_148,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "LXGWWenKaiTC-Medium.ttf",
                url: "https://github.com/lxgw/LxgwWenkaiTC/releases/download/v1.530/LXGWWenKaiTC-Medium.ttf",
                sha256: "649efd8516f42d36eacc05480d5dbd2713fb28fbd2bbee8ea76fc40875045c49",
                size: 15_122_300,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "LXGW WenKai TC",
    label: "LXGW WenKai TC · 霞鶩文楷 TC",
    lang: hanstat_reading_core::lang::Lang::Zh,
    serif: true,
    note: "Kai (楷) style with Traditional character forms",
    sample: SAMPLE_TC,
};

pub const LXGW_NEO_ZHISONG: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "lxgw-neo-zhisong-1.071",
        title: "LXGW Neo ZhiSong 1.071 (霞鹜新致宋)",
        description: "Song (宋) style serif Chinese font.",
        licence: "IPA Font License 1.0",
        homepage: "https://github.com/lxgw/LxgwNeoZhiSong",
        files: &[ModelFile {
            name: "LXGWNeoZhiSong.ttf",
            url: "https://github.com/lxgw/LxgwNeoZhiSong/releases/download/v1.071/LXGWNeoZhiSong.ttf",
            sha256: "fd5856f9e43513ab1ed6e50abd057b37b50f15faae1ff292c028049f168cb44f",
            size: 10_483_620,
            unpack: Unpack::Keep,
        }],
    },
    family: "LXGW Neo ZhiSong",
    label: "LXGW Neo ZhiSong · 霞鹜新致宋",
    lang: hanstat_reading_core::lang::Lang::Zh,
    serif: true,
    note: "Song (宋) style serif",
    sample: SAMPLE_SC,
};

pub const LXGW_NEO_XIHEI: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "lxgw-neo-xihei-1.309",
        title: "LXGW Neo XiHei 1.309 (霞鹜新晰黑)",
        description: "Hei (黑) style sans-serif Chinese font.",
        licence: "IPA Font License 1.0",
        homepage: "https://github.com/lxgw/LxgwNeoXiHei",
        files: &[ModelFile {
            name: "LXGWNeoXiHei.ttf",
            url: "https://github.com/lxgw/LxgwNeoXiHei/releases/download/v1.309/LXGWNeoXiHei.ttf",
            sha256: "2e938517d1bb2d23c452829bac6c2830a4577d9eebbad22445c5c4191eb4308f",
            size: 7_475_784,
            unpack: Unpack::Keep,
        }],
    },
    family: "LXGW Neo XiHei",
    label: "LXGW Neo XiHei · 霞鹜新晰黑",
    lang: hanstat_reading_core::lang::Lang::Zh,
    serif: false,
    note: "Hei (黑) style sans serif",
    sample: SAMPLE_SC,
};

pub const JF_OPENHUNINN: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "jf-openhuninn-2.1",
        title: "jf open huninn 2.1 (jf open 粉圓)",
        description: "Rounded sans-serif font with Traditional character forms.",
        licence: "OFL-1.1",
        homepage: "https://github.com/justfont/open-huninn-font",
        files: &[ModelFile {
            name: "jf-openhuninn-2.1.ttf",
            url: "https://github.com/justfont/open-huninn-font/releases/download/v2.1/jf-openhuninn-2.1.ttf",
            sha256: "9d5bf4932d31fe94c18cd8cfddc98bc1b14ce10f4e354c682179db290a99c825",
            size: 4_911_464,
            unpack: Unpack::Keep,
        }],
    },
    family: "jf-openhuninn-2.1",
    label: "jf open huninn · jf open 粉圓",
    lang: hanstat_reading_core::lang::Lang::Zh,
    serif: false,
    note: "Rounded sans serif with Traditional character forms",
    sample: SAMPLE_TC,
};

pub const NANUM_MYEONGJO: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "nanum-myeongjo-2.032",
        title: "Nanum Myeongjo 2.032 (Sandoll Communication, NHN)",
        description: "The default serif font for Korean books in the reader.",
        licence: "OFL-1.1",
        homepage: "https://github.com/google/fonts/tree/main/ofl/nanummyeongjo",
        files: &[
            ModelFile {
                name: "NanumMyeongjo-Regular.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/nanummyeongjo/",
                    "NanumMyeongjo-Regular.ttf"
                ),
                sha256: "7ed9e8653a8ed04285d51dc343ffea6eb3d9c73afc27383ea8929ee4ffd03205",
                size: 3_058_408,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "NanumMyeongjo-Bold.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/nanummyeongjo/",
                    "NanumMyeongjo-Bold.ttf"
                ),
                sha256: "bc9ed8e60d93fe6db054b8fb988481b625f2eef8cb2317ad0e9834681b8fe3f3",
                size: 3_074_720,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "NanumMyeongjo-ExtraBold.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/nanummyeongjo/",
                    "NanumMyeongjo-ExtraBold.ttf"
                ),
                sha256: "60c0077fce069ba90ae97c0a3679f6eb3712e0ca637bdd0c15b72d335ec46db7",
                size: 3_180_888,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "OFL.txt",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/nanummyeongjo/",
                    "OFL.txt"
                ),
                sha256: "8eb1c1019fe7fe6d0b6e7d7bbbba1d9cbdd969d8c5f26455708f6cfb8a77284c",
                size: 4_497,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "NanumMyeongjo",
    label: "Nanum Myeongjo · 나눔명조",
    lang: hanstat_reading_core::lang::Lang::Ko,
    serif: true,
    note: "The desktop's default serif for Korean books",
    sample: SAMPLE_KO,
};

pub const RIDI_BATANG: FontDownloadSpec = FontDownloadSpec {
    model: Model {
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
    },
    family: "RIDIBatang",
    label: "RIDIBatang · 리디바탕",
    lang: hanstat_reading_core::lang::Lang::Ko,
    serif: true,
    note: "RIDI's e-book serif",
    sample: SAMPLE_KO,
};

pub const GOWUN_BATANG: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "gowun-batang-2.000",
        title: "Gowun Batang 2.000",
        description: "An optional serif font for Korean books in the reader.",
        licence: "OFL-1.1",
        homepage: "https://github.com/google/fonts/tree/main/ofl/gowunbatang",
        files: &[
            ModelFile {
                name: "GowunBatang-Regular.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/gowunbatang/",
                    "GowunBatang-Regular.ttf"
                ),
                sha256: "466c593e7147412e748af4856d5ad14709b5a860bdf62b9c2546f2c5874e9849",
                size: 8_433_296,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "GowunBatang-Bold.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/gowunbatang/",
                    "GowunBatang-Bold.ttf"
                ),
                sha256: "dbfcaa646e5831e7478524924f02906f550285a5050699b4e38c9950b3ec4b94",
                size: 8_178_712,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "OFL.txt",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/gowunbatang/",
                    "OFL.txt"
                ),
                sha256: "49a57cc769fa9affd6eefb9070a61e3d3f6b757c97cafb15848bc6d1c81acc78",
                size: 4_397,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "Gowun Batang",
    label: "Gowun Batang · 고운바탕",
    lang: hanstat_reading_core::lang::Lang::Ko,
    serif: true,
    note: "Gentle serif",
    sample: SAMPLE_KO,
};

pub const HAHMLET: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "hahmlet-1.002",
        title: "Hahmlet 1.002",
        description: "An optional serif font for Korean books in the reader.",
        licence: "OFL-1.1",
        homepage: "https://github.com/google/fonts/tree/main/ofl/hahmlet",
        files: &[
            ModelFile {
                name: "Hahmlet.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/hahmlet/",
                    "Hahmlet%5Bwght%5D.ttf"
                ),
                sha256: "892bffe530255770a7435226154a02f519055ff6bedf64254f37f21d15a59279",
                size: 3_559_144,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "OFL.txt",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/hahmlet/",
                    "OFL.txt"
                ),
                sha256: "ddadb10d28a303e3ef3b1f7ec55d3027903b9ec566d2f87d3ee03f3c87c91711",
                size: 4_477,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "Hahmlet",
    label: "Hahmlet · 함렛",
    lang: hanstat_reading_core::lang::Lang::Ko,
    serif: true,
    note: "Modern serif, all weights",
    sample: SAMPLE_KO,
};

pub const NOTO_SERIF_KR: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "noto-serif-kr-2.003",
        title: "Noto Serif KR 2.003",
        description: "An optional serif font for Korean books in the reader.",
        licence: "OFL-1.1",
        homepage: "https://github.com/google/fonts/tree/main/ofl/notoserifkr",
        files: &[
            ModelFile {
                name: "NotoSerifKR.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/notoserifkr/",
                    "NotoSerifKR%5Bwght%5D.ttf"
                ),
                sha256: "11f8d5de6f1b79195efba3828aaa2ec95c1178f5ae976fb23c8d53250a9938f3",
                size: 23_795_420,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "OFL.txt",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/notoserifkr/",
                    "OFL.txt"
                ),
                sha256: "5e0da210fb04058a8c0087985d2d456b931c2579811a49655721d3cf0c36b6d6",
                size: 4_350,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "Noto Serif KR",
    label: "Noto Serif KR · 본명조",
    lang: hanstat_reading_core::lang::Lang::Ko,
    serif: true,
    note: "Google's Korean serif, all weights",
    sample: SAMPLE_KO,
};

pub const PRETENDARD: FontDownloadSpec = FontDownloadSpec {
    model: Model {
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
    },
    family: "Pretendard Variable",
    label: "Pretendard · 프리텐다드",
    lang: hanstat_reading_core::lang::Lang::Ko,
    serif: false,
    note: "Clean sans serif, all weights",
    sample: SAMPLE_KO,
};

pub const GOWUN_DODUM: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "gowun-dodum-1.000",
        title: "Gowun Dodum (Yanghee Ryu)",
        description: "Gentle humanist sans-serif font for Korean books in the reader.",
        licence: "OFL-1.1",
        homepage: "https://github.com/google/fonts/tree/main/ofl/gowundodum",
        files: &[
            ModelFile {
                name: "GowunDodum-Regular.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/gowundodum/",
                    "GowunDodum-Regular.ttf"
                ),
                sha256: "a6e457933227483a11758fd0947bc74422a106d46f0bf057fdaa5af94a30067d",
                size: 7_229_088,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "OFL.txt",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/gowundodum/",
                    "OFL.txt"
                ),
                sha256: "a7c73f9521cd646bbdfb6684c99a62311bbd7bce11898dc11ef0b3c69eda1aca",
                size: 4_395,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "Gowun Dodum",
    label: "Gowun Dodum · 고운돋움",
    lang: hanstat_reading_core::lang::Lang::Ko,
    serif: false,
    note: "Gentle humanist sans serif",
    sample: SAMPLE_KO,
};

pub const NOTO_SANS_KR: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "noto-sans-kr-2.004",
        title: "Noto Sans KR (Google)",
        description: "Google's Korean sans-serif variable font for the reader.",
        licence: "OFL-1.1",
        homepage: "https://github.com/google/fonts/tree/main/ofl/notosanskr",
        files: &[
            ModelFile {
                name: "NotoSansKR.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/notosanskr/",
                    "NotoSansKR%5Bwght%5D.ttf"
                ),
                sha256: "194018e6b2b293a7964f037b25c0249ce1418bc9ab3c971060a03aa57861e252",
                size: 10_414_588,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "OFL.txt",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/notosanskr/",
                    "OFL.txt"
                ),
                sha256: "1c05c68c34f9708415aada51f17e1b0092d2cea709bf4a94cd38114f9e73d7d9",
                size: 4_388,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "Noto Sans KR",
    label: "Noto Sans KR · 본고딕",
    lang: hanstat_reading_core::lang::Lang::Ko,
    serif: false,
    note: "Google's Korean sans serif, all weights",
    sample: SAMPLE_KO,
};

pub const KLEE_ONE: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "klee-one-1.000",
        title: "Klee One (Fontworks)",
        description: "Handwritten textbook (Kyokasho) style Japanese font for comfortable reading.",
        licence: "OFL-1.1",
        homepage: "https://github.com/google/fonts/tree/main/ofl/kleeone",
        files: &[
            ModelFile {
                name: "KleeOne-Regular.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/kleeone/",
                    "KleeOne-Regular.ttf"
                ),
                sha256: "bf4063f030cc2ae6adf0a11424a1888e5c0eb4438f1f6d02f52294af868e9b3a",
                size: 8_724_204,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "KleeOne-SemiBold.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/kleeone/",
                    "KleeOne-SemiBold.ttf"
                ),
                sha256: "b031ec426c23ca1143ef1f7d58bee7a79efe119ed654152f121c922202b303fd",
                size: 8_905_128,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "OFL.txt",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/kleeone/",
                    "OFL.txt"
                ),
                sha256: "e376b0df8e8a2345a9533db6f0a5333a1107975569ad9d1973a7ee557161ca38",
                size: 4_479,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "Klee One",
    label: "Klee One · クレー One",
    lang: hanstat_reading_core::lang::Lang::Ja,
    serif: true,
    note: "Handwritten textbook (Kyokasho / Kai) style",
    sample: SAMPLE_JA,
};

pub const SHIPPORI_MINCHO: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "shippori-mincho-3.000",
        title: "Shippori Mincho (FONTDASU)",
        description: "Literary Japanese Mincho serif designed for long-form novel reading.",
        licence: "OFL-1.1",
        homepage: "https://github.com/google/fonts/tree/main/ofl/shipporimincho",
        files: &[
            ModelFile {
                name: "ShipporiMincho-Regular.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/shipporimincho/",
                    "ShipporiMincho-Regular.ttf"
                ),
                sha256: "769b5269f0f9bc6534b352c0e6bd856a566e03ff788f107191c2d835863570b2",
                size: 8_677_284,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "ShipporiMincho-Medium.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/shipporimincho/",
                    "ShipporiMincho-Medium.ttf"
                ),
                sha256: "700e505afc4cded2338eba29478a041e04c1c2ea5114fbb3e0b04e76c302c5d8",
                size: 8_678_848,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "ShipporiMincho-Bold.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/shipporimincho/",
                    "ShipporiMincho-Bold.ttf"
                ),
                sha256: "63bc4eddc74793f671c3ab827c5175e773ffbe569d0bf50ee65375ea9e3bc286",
                size: 8_563_788,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "OFL.txt",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/shipporimincho/",
                    "OFL.txt"
                ),
                sha256: "41fba056279be5f45ff9a99e44b7b53897b42732f5806d8e666e0ab49ac6bd38",
                size: 4_399,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "Shippori Mincho",
    label: "Shippori Mincho · しっぽり明朝",
    lang: hanstat_reading_core::lang::Lang::Ja,
    serif: true,
    note: "Literary book Mincho serif",
    sample: SAMPLE_JA,
};

pub const BIZ_UDMINCHO: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "biz-udmincho-1.000",
        title: "BIZ UDMincho (Morisawa)",
        description: "High-legibility Universal Design Mincho serif for Japanese reading.",
        licence: "OFL-1.1",
        homepage: "https://github.com/google/fonts/tree/main/ofl/bizudmincho",
        files: &[
            ModelFile {
                name: "BIZUDMincho-Regular.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/bizudmincho/",
                    "BIZUDMincho-Regular.ttf"
                ),
                sha256: "468ee6d9b149ca144809e03841bf18740ecf014e055a00da6ecaf1aaf4165af2",
                size: 6_153_932,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "BIZUDMincho-Bold.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/bizudmincho/",
                    "BIZUDMincho-Bold.ttf"
                ),
                sha256: "1f077f8f84c1e09d5c4acdd6828048180c2f733ae5ae13271f48cf01bee4ae83",
                size: 7_107_032,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "OFL.txt",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/bizudmincho/",
                    "OFL.txt"
                ),
                sha256: "ef0ed524b3bd012f37015e986809eed6f67905456ebfc1ebd7fcc2765282ee01",
                size: 4_408,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "BIZ UDMincho",
    label: "BIZ UDMincho · BIZ UD明朝",
    lang: hanstat_reading_core::lang::Lang::Ja,
    serif: true,
    note: "Universal Design Mincho serif (Morisawa)",
    sample: SAMPLE_JA,
};

pub const ZEN_OLD_MINCHO: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "zen-old-mincho-1.000",
        title: "Zen Old Mincho (Yoshimichi Ohira)",
        description: "Classic print-style Japanese Mincho serif.",
        licence: "OFL-1.1",
        homepage: "https://github.com/google/fonts/tree/main/ofl/zenoldmincho",
        files: &[
            ModelFile {
                name: "ZenOldMincho-Regular.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/zenoldmincho/",
                    "ZenOldMincho-Regular.ttf"
                ),
                sha256: "4c051a78a21c4e8e9dccf1c754776d33f356b8cc6ef95d9b64761b9bae814b84",
                size: 5_442_512,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "ZenOldMincho-Bold.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/zenoldmincho/",
                    "ZenOldMincho-Bold.ttf"
                ),
                sha256: "d6b95c1ff45c8dac153d28961e4c37d7d03b648330c71f884d124dc652a13c0d",
                size: 5_436_460,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "OFL.txt",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/zenoldmincho/",
                    "OFL.txt"
                ),
                sha256: "469d214f9842809659c827b7f2adaf40ec0df6efdd5fe18b7127665c32aafaec",
                size: 4_399,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "Zen Old Mincho",
    label: "Zen Old Mincho · Zenオールド明朝",
    lang: hanstat_reading_core::lang::Lang::Ja,
    serif: true,
    note: "Classic paperback Mincho serif",
    sample: SAMPLE_JA,
};

pub const NOTO_SERIF_JP: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "noto-serif-jp-2.003",
        title: "Noto Serif JP (Google)",
        description: "Google's Japanese Mincho serif variable font, all weights.",
        licence: "OFL-1.1",
        homepage: "https://github.com/google/fonts/tree/main/ofl/notoserifjp",
        files: &[
            ModelFile {
                name: "NotoSerifJP.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/notoserifjp/",
                    "NotoSerifJP%5Bwght%5D.ttf"
                ),
                sha256: "2fd527ba12b6a44ec30d796d633360da0aeba6c5d4af1304ce12bb4dc15a7dfc",
                size: 13_574_352,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "OFL.txt",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/notoserifjp/",
                    "OFL.txt"
                ),
                sha256: "5e0da210fb04058a8c0087985d2d456b931c2579811a49655721d3cf0c36b6d6",
                size: 4_350,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "Noto Serif JP",
    label: "Noto Serif JP · 源ノ明朝",
    lang: hanstat_reading_core::lang::Lang::Ja,
    serif: true,
    note: "Google's Japanese serif, all weights",
    sample: SAMPLE_JA,
};

pub const ZEN_MARU_GOTHIC: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "zen-maru-gothic-1.000",
        title: "Zen Maru Gothic (Yoshimichi Ohira)",
        description: "Soft rounded Japanese Gothic sans-serif font.",
        licence: "OFL-1.1",
        homepage: "https://github.com/google/fonts/tree/main/ofl/zenmarugothic",
        files: &[
            ModelFile {
                name: "ZenMaruGothic-Regular.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/zenmarugothic/",
                    "ZenMaruGothic-Regular.ttf"
                ),
                sha256: "a0c0b53543e0993ae2225e629c833f3d51495ad31720694ff112ce4ce11111ef",
                size: 3_832_756,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "ZenMaruGothic-Medium.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/zenmarugothic/",
                    "ZenMaruGothic-Medium.ttf"
                ),
                sha256: "3cfdb98a13571ede17fcc769f5093a97c38b80a7b9b2ab754a26b4d822092b3b",
                size: 3_810_988,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "ZenMaruGothic-Bold.ttf",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/zenmarugothic/",
                    "ZenMaruGothic-Bold.ttf"
                ),
                sha256: "fe24426b9c8b5523a0146a8235c8674eccf0493af354a53ec895c3596d9eb745",
                size: 3_779_008,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "OFL.txt",
                url: concat!(
                    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/zenmarugothic/",
                    "OFL.txt"
                ),
                sha256: "2a20cf7ce1909d8ee1e949095d340f7d7656705f7c810a2d6faf56800ad0cb3d",
                size: 4_402,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "Zen Maru Gothic",
    label: "Zen Maru Gothic · Zen丸ゴシック",
    lang: hanstat_reading_core::lang::Lang::Ja,
    serif: false,
    note: "Soft rounded Gothic sans serif",
    sample: SAMPLE_JA,
};

const SAMPLE_LATIN: &str = "Quick foxes, œuvre, Übermaß, señor";

pub const LITERATA: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "font-literata",
        title: "Literata",
        description: "Literary variable serif designed for long-form e-book reading (Regular + Italic).",
        licence: "SIL Open Font License 1.1",
        homepage: "https://fonts.google.com/specimen/Literata",
        files: &[
            ModelFile {
                name: "Literata-Regular.ttf",
                url: "https://github.com/google/fonts/raw/main/ofl/literata/Literata%5Bopsz%2Cwght%5D.ttf",
                sha256: "b41138c9373112f32abb589cc22e8674b06ed4048b0c513be922bdd26f274440",
                size: 955_132,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "Literata-Italic.ttf",
                url: "https://github.com/google/fonts/raw/main/ofl/literata/Literata-Italic%5Bopsz%2Cwght%5D.ttf",
                sha256: "d483dfaeba9cbf4ce71d32a52ee65df82f7e35b15fff8d1011cdb242d1fcd465",
                size: 902_728,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "Literata",
    label: "Literata",
    lang: hanstat_reading_core::lang::Lang::En,
    serif: true,
    note: "Optical-size book serif with crisp italics (default Latin serif)",
    sample: SAMPLE_LATIN,
};

pub const EB_GARAMOND: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "font-eb-garamond",
        title: "EB Garamond",
        description: "Classical Renaissance literary serif (Regular + Italic).",
        licence: "SIL Open Font License 1.1",
        homepage: "https://fonts.google.com/specimen/EB+Garamond",
        files: &[
            ModelFile {
                name: "EBGaramond-Regular.ttf",
                url: "https://github.com/google/fonts/raw/main/ofl/ebgaramond/EBGaramond%5Bwght%5D.ttf",
                sha256: "ef9512f92f6d579e5dc75af59a5a4b1b8b47d2eda89e00b954d44520e5369027",
                size: 851_176,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "EBGaramond-Italic.ttf",
                url: "https://github.com/google/fonts/raw/main/ofl/ebgaramond/EBGaramond-Italic%5Bwght%5D.ttf",
                sha256: "bba2c4499c93c9612b90b9825d32b07da52fce2fe57562a1eb6b833553f93c4e",
                size: 754_468,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "EB Garamond",
    label: "EB Garamond",
    lang: hanstat_reading_core::lang::Lang::En,
    serif: true,
    note: "Classical literary serif with true italics & small caps",
    sample: SAMPLE_LATIN,
};

pub const SOURCE_SERIF_4: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "font-source-serif-4",
        title: "Source Serif 4",
        description: "Adobe transitional book serif with optical sizing (Regular + Italic).",
        licence: "SIL Open Font License 1.1",
        homepage: "https://fonts.google.com/specimen/Source+Serif+4",
        files: &[
            ModelFile {
                name: "SourceSerif4-Regular.ttf",
                url: "https://github.com/google/fonts/raw/main/ofl/sourceserif4/SourceSerif4%5Bopsz%2Cwght%5D.ttf",
                sha256: "97b2d4da6e3cb494b5a1e66ae176914d852ccabef49e0c02c0df25f3e39aca0b",
                size: 1_209_508,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "SourceSerif4-Italic.ttf",
                url: "https://github.com/google/fonts/raw/main/ofl/sourceserif4/SourceSerif4-Italic%5Bopsz%2Cwght%5D.ttf",
                sha256: "15fbc7e4679489a501998c3669272637a6646388ef7e4bd77eebb5bf967a1f42",
                size: 855_432,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "Source Serif 4",
    label: "Source Serif 4",
    lang: hanstat_reading_core::lang::Lang::En,
    serif: true,
    note: "Adobe transitional serif built for editorial prose",
    sample: SAMPLE_LATIN,
};

pub const LORA: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "font-lora",
        title: "Lora",
        description: "Well-balanced contemporary literary serif (Regular + Italic).",
        licence: "SIL Open Font License 1.1",
        homepage: "https://fonts.google.com/specimen/Lora",
        files: &[
            ModelFile {
                name: "Lora-Regular.ttf",
                url: "https://github.com/google/fonts/raw/main/ofl/lora/Lora%5Bwght%5D.ttf",
                sha256: "822a6621ccbe8d97d20ac88c1c41f5615c9c2c202eaa75f272cd452aac6475a7",
                size: 212_196,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "Lora-Italic.ttf",
                url: "https://github.com/google/fonts/raw/main/ofl/lora/Lora-Italic%5Bwght%5D.ttf",
                sha256: "22d8d8854b53807aa664ca34f2031a9ed57a1d0dea296b8b96cdd3aad937a2b3",
                size: 221_232,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "Lora",
    label: "Lora",
    lang: hanstat_reading_core::lang::Lang::En,
    serif: true,
    note: "Warm calligraphic contemporary serif",
    sample: SAMPLE_LATIN,
};

pub const AMARON: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "font-amaron-0.26",
        title: "Amaron",
        description: "Nico Verbruggen's wider Bitter, a slab serif for e-readers (Regular, Italic, Bold, Bold Italic).",
        licence: "SIL Open Font License 1.1",
        homepage: "https://github.com/nicoverbruggen/amaron",
        files: &[ModelFile {
            name: "Amaron.zip",
            url: "https://github.com/nicoverbruggen/amaron/releases/download/v0.26/Amaron.zip",
            sha256: "d49348bef0a01f47e6665766e36c5761392849950595c138adc3b896cf9450fc",
            size: 485_280,
            unpack: Unpack::Zip(&[
                Member {
                    path: "Amaron-Regular.ttf",
                    name: "Amaron-Regular.ttf",
                    size: 319_420,
                },
                Member {
                    path: "Amaron-Italic.ttf",
                    name: "Amaron-Italic.ttf",
                    size: 314_052,
                },
                Member {
                    path: "Amaron-Bold.ttf",
                    name: "Amaron-Bold.ttf",
                    size: 319_660,
                },
                Member {
                    path: "Amaron-BoldItalic.ttf",
                    name: "Amaron-BoldItalic.ttf",
                    size: 314_324,
                },
                Member {
                    path: "LICENSE.txt",
                    name: "LICENSE.txt",
                    size: 4_679,
                },
            ]),
        }],
    },
    family: "Amaron",
    label: "Amaron",
    lang: hanstat_reading_core::lang::Lang::En,
    serif: true,
    note: "Wide, open slab serif with sturdy strokes",
    sample: SAMPLE_LATIN,
};

pub const LIBRON: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "font-libron-0.33",
        title: "Libron",
        description: "Nico Verbruggen's calm book serif for e-readers, drawn from Newsreader (Regular, Italic, Bold, Bold Italic).",
        licence: "SIL Open Font License 1.1",
        homepage: "https://github.com/nicoverbruggen/libron",
        files: &[ModelFile {
            name: "Libron.zip",
            url: "https://github.com/nicoverbruggen/libron/releases/download/v0.33/Libron.zip",
            sha256: "ba1d39c9446804acf4ddca95fb6b0a1580b92bad65f3a06552429ed53f458ac4",
            size: 524_039,
            unpack: Unpack::Zip(&[
                Member {
                    path: "Libron-Regular.ttf",
                    name: "Libron-Regular.ttf",
                    size: 249_788,
                },
                Member {
                    path: "Libron-Italic.ttf",
                    name: "Libron-Italic.ttf",
                    size: 259_456,
                },
                Member {
                    path: "Libron-Bold.ttf",
                    name: "Libron-Bold.ttf",
                    size: 249_828,
                },
                Member {
                    path: "Libron-BoldItalic.ttf",
                    name: "Libron-BoldItalic.ttf",
                    size: 259_996,
                },
            ]),
        }],
    },
    family: "Libron",
    label: "Libron",
    lang: hanstat_reading_core::lang::Lang::En,
    serif: true,
    note: "Calm, neutral book serif made for e-readers",
    sample: SAMPLE_LATIN,
};

pub const SOURCE_SANS_3: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "font-source-sans-3",
        title: "Source Sans 3",
        description: "Clean Adobe humanist sans serif for long reading (Regular + Italic).",
        licence: "SIL Open Font License 1.1",
        homepage: "https://fonts.google.com/specimen/Source+Sans+3",
        files: &[
            ModelFile {
                name: "SourceSans3-Regular.ttf",
                url: "https://github.com/google/fonts/raw/main/ofl/sourcesans3/SourceSans3%5Bwght%5D.ttf",
                sha256: "042fe2cc0b933e328410d7acbd0aa6a1873dca5aef81875f4bc214b08825c7b9",
                size: 646_340,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "SourceSans3-Italic.ttf",
                url: "https://github.com/google/fonts/raw/main/ofl/sourcesans3/SourceSans3-Italic%5Bwght%5D.ttf",
                sha256: "39e3ab05ccd7cb94907c31005bb5bec1d5432f0b096a2b782976e217a540eb6c",
                size: 395_372,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "Source Sans 3",
    label: "Source Sans 3",
    lang: hanstat_reading_core::lang::Lang::En,
    serif: false,
    note: "Clean humanist sans serif for screen reading",
    sample: SAMPLE_LATIN,
};

pub const ATKINSON_HYPERLEGIBLE_NEXT: FontDownloadSpec = FontDownloadSpec {
    model: Model {
        id: "font-atkinson-hyperlegible-next",
        title: "Atkinson Hyperlegible Next",
        description: "High-legibility sans serif from the Braille Institute (Regular + Italic).",
        licence: "SIL Open Font License 1.1",
        homepage: "https://fonts.google.com/specimen/Atkinson+Hyperlegible+Next",
        files: &[
            ModelFile {
                name: "AtkinsonHyperlegibleNext-Regular.ttf",
                url: "https://github.com/google/fonts/raw/main/ofl/atkinsonhyperlegiblenext/AtkinsonHyperlegibleNext%5Bwght%5D.ttf",
                sha256: "5a455d1cfa099b601ab70751bb9673e8fe1854dc4500c80e1a220d0d75e31745",
                size: 114_552,
                unpack: Unpack::Keep,
            },
            ModelFile {
                name: "AtkinsonHyperlegibleNext-Italic.ttf",
                url: "https://github.com/google/fonts/raw/main/ofl/atkinsonhyperlegiblenext/AtkinsonHyperlegibleNext-Italic%5Bwght%5D.ttf",
                sha256: "ce9cffed32742ad2d9238c561a93220385e5934cdc02b8eb4097a50efa957dc6",
                size: 123_916,
                unpack: Unpack::Keep,
            },
        ],
    },
    family: "Atkinson Hyperlegible Next",
    label: "Atkinson Hyperlegible Next",
    lang: hanstat_reading_core::lang::Lang::En,
    serif: false,
    note: "Maximum character distinction for low-fatigue reading",
    sample: SAMPLE_LATIN,
};

/// All 25 downloadable reader fonts (5 Chinese + 6 Japanese + 8 Korean + 6 Latin).
pub const FONT_DOWNLOADS: &[FontDownloadSpec] = &[
    LXGW_WENKAI_SCREEN,
    LXGW_WENKAI_TC,
    LXGW_NEO_ZHISONG,
    LXGW_NEO_XIHEI,
    JF_OPENHUNINN,
    KLEE_ONE,
    SHIPPORI_MINCHO,
    BIZ_UDMINCHO,
    ZEN_OLD_MINCHO,
    NOTO_SERIF_JP,
    ZEN_MARU_GOTHIC,
    NANUM_MYEONGJO,
    RIDI_BATANG,
    GOWUN_BATANG,
    HAHMLET,
    NOTO_SERIF_KR,
    PRETENDARD,
    GOWUN_DODUM,
    NOTO_SANS_KR,
    LITERATA,
    EB_GARAMOND,
    SOURCE_SERIF_4,
    LORA,
    AMARON,
    LIBRON,
    SOURCE_SANS_3,
    ATKINSON_HYPERLEGIBLE_NEXT,
];

/// Ensure `GF` stays referenced even though `concat!` literals spell out URLs.
pub fn google_fonts_base() -> &'static str {
    GF
}

impl ModelFile {
    /// Whether this file (or all its unpacked members) exists with the expected size in `dir`.
    pub fn is_present(&self, dir: &Path) -> bool {
        let ok = |name: &str, size: u64| {
            std::fs::metadata(dir.join(name))
                .map(|m| m.is_file() && (size == 0 || m.len() == size))
                .unwrap_or(false)
        };
        match self.unpack {
            Unpack::Keep => ok(self.name, self.size),
            Unpack::Zip(ms) | Unpack::TarGz(ms) => ms.iter().all(|m| ok(m.name, m.size)),
            Unpack::ZipFolder { check, .. } => {
                dir.join(FOLDER_DONE).is_file() && check.iter().all(|m| ok(m.name, m.size))
            }
        }
    }
}

impl Model {
    pub fn is_present_at(&self, dir: &Path) -> bool {
        self.files.iter().all(|f| f.is_present(dir))
    }

    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// Compute lowercase hex SHA-256 of a file on disk without loading it all into RAM.
pub fn sha256_file(path: &Path) -> io::Result<(String, u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    let hex: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok((hex, total))
}

fn save_member(reader: &mut dyn Read, dir: &Path, member: &Member) -> Result<(), String> {
    let dest = dir.join(member.name);
    let tmp = PathBuf::from(format!("{}.part", dest.display()));
    let mut out = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let copied = if member.size == 0 {
        io::copy(reader, &mut out)
    } else {
        io::copy(&mut reader.take(member.size + 1), &mut out)
    }
    .map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", member.name)
    })?;
    drop(out);
    if member.size != 0 && copied != member.size {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!(
            "{}: expected {} bytes, got {copied}",
            member.name, member.size
        ));
    }
    if let Err(e) = std::fs::rename(&tmp, &dest) {
        let _ = std::fs::remove_file(&tmp);
        if std::fs::metadata(&dest).is_ok_and(|m| member.size == 0 || m.len() == member.size) {
            return Ok(());
        }
        return Err(format!("{}: {e}", dest.display()));
    }
    Ok(())
}

/// Extract pinned `members` from a `.zip` archive into `dir`, checking exact sizes.
pub fn unpack_zip_members(archive: &Path, dir: &Path, members: &[Member]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = std::fs::File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| format!("{}: invalid zip: {e}", archive.display()))?;
    for member in members {
        let mut entry = zip
            .by_name(member.path)
            .map_err(|_| format!("{} is missing {}", archive.display(), member.path))?;
        save_member(&mut entry, dir, member)?;
    }
    Ok(())
}

/// Extract everything under `folder` of a verified `.zip` archive into `dir`.
pub fn unpack_zip_folder(archive: &Path, dir: &Path, folder: &str) -> Result<(), String> {
    let error = |e: &dyn std::fmt::Display| format!("{}: {e}", archive.display());
    let _ = std::fs::remove_file(dir.join(FOLDER_DONE));
    let file = std::fs::File::open(archive).map_err(|e| error(&e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| error(&e))?;
    let mut found = false;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| error(&e))?;
        let Some(path) = entry.enclosed_name() else {
            return Err(error(&"a file would leave its folder"));
        };
        let Ok(path) = path.strip_prefix(folder) else {
            continue;
        };
        if entry.is_dir() || path.as_os_str().is_empty() {
            continue;
        }
        let dest = dir.join(path);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| error(&e))?;
        }
        let mut out = std::fs::File::create(&dest).map_err(|e| error(&e))?;
        io::copy(&mut entry, &mut out).map_err(|e| error(&e))?;
        found = true;
    }
    if !found {
        return Err(error(&format!("nothing in {folder}")));
    }
    std::fs::write(dir.join(FOLDER_DONE), []).map_err(|e| error(&e))
}

/// Extract pinned `members` from a `.tar.gz` / `.tgz` archive into `dir`, checking exact sizes.
pub fn unpack_tar_gz_members(archive: &Path, dir: &Path, members: &[Member]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = std::fs::File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let gz = flate2::read::GzDecoder::new(file);
    let mut tar = tar::Archive::new(gz);
    let mut found = vec![false; members.len()];
    let entries = tar
        .entries()
        .map_err(|e| format!("{}: invalid tar.gz: {e}", archive.display()))?;
    for entry in entries {
        let mut entry = entry.map_err(|e| format!("{}: {e}", archive.display()))?;
        let path = entry
            .path()
            .map_err(|e| format!("{}: {e}", archive.display()))?;
        let path_str = path.to_string_lossy();
        let clean = path_str.trim_start_matches("./");
        if let Some(idx) = members.iter().position(|m| m.path == clean) {
            save_member(&mut entry, dir, &members[idx])?;
            found[idx] = true;
        }
    }
    for (idx, ok) in found.iter().enumerate() {
        if !ok {
            return Err(format!(
                "{} is missing {}",
                archive.display(),
                members[idx].path
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zip_folder_unpacks_with_its_folders_and_an_unfinished_one_does_not_count() {
        use std::io::Write as _;
        let dir = std::env::temp_dir().join(format!("yedu-zip-folder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let archive = dir.join("a.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        for (name, text) in [
            ("README", "no"),
            ("res/lib", "library"),
            ("res/m/x.bin", "model"),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let file = ModelFile {
            name: "a.zip",
            url: "",
            sha256: "",
            size: 0,
            unpack: Unpack::ZipFolder {
                folder: "res/",
                check: &[Member {
                    path: "res/lib",
                    name: "lib",
                    size: 7,
                }],
            },
        };
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        assert!(!file.is_present(&out));
        unpack_zip_folder(&archive, &out, "res/").unwrap();
        assert!(file.is_present(&out));
        assert_eq!(std::fs::read(out.join("m/x.bin")).unwrap(), b"model");
        assert!(!out.join("README").exists());
        std::fs::remove_file(out.join(FOLDER_DONE)).unwrap();
        assert!(!file.is_present(&out));
        assert!(unpack_zip_folder(&archive, &out, "other/").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn catalog_invariants_hold() {
        assert_eq!(FONT_DOWNLOADS.len(), 27);
        assert_eq!(FONT_DOWNLOADS.iter().filter(|f| f.lang.is_zh()).count(), 5);
        assert_eq!(FONT_DOWNLOADS.iter().filter(|f| f.lang.is_ja()).count(), 6);
        assert_eq!(FONT_DOWNLOADS.iter().filter(|f| f.lang.is_ko()).count(), 8);
        assert_eq!(
            FONT_DOWNLOADS.iter().filter(|f| f.lang.is_latin()).count(),
            8
        );
        for f in FONT_DOWNLOADS {
            assert!(!f.model.files.is_empty(), "{}", f.model.id);
            for file in f.model.files {
                assert_eq!(file.sha256.len(), 64, "{}", file.name);
                assert!(file.size > 0, "{}", file.name);
                assert!(file.url.starts_with("https://"), "{}", file.url);
            }
        }
        assert_eq!(LTP.files.len(), 1);
        assert_eq!(SUDACHI.files.len(), 1);
        assert!(matches!(KIWI_WEIGHTS.unpack, Unpack::TarGz(ms) if ms.len() == 10));
    }
}
