//! Test models: where they come from, and a downloader that fetches each once into the cargo
//! target directory.
#![allow(dead_code, reason = "each test program uses a part")]

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};

use sha2::{Digest, Sha256};

/// Larger files are downloaded at a capped rate.
const CAPPED_ABOVE: u64 = 100_000_000;

/// A model file at a fixed revision. `tests/README.md` lists the licences.
pub struct TestModel {
    file: &'static str,
    /// Repository and revision on huggingface.co, and the path inside it.
    source: &'static str,
    size: u64,
    sha256: &'static str,
}

pub const STORIES: TestModel = TestModel {
    file: "stories260K.gguf",
    source: "ggml-org/models-moved/resolve/499bc8821c6b12b4e53c5bffcb21ec206f212d81/tinyllamas/stories260K.gguf",
    size: 1_185_376,
    sha256: "270cba1bd5109f42d03350f60406024560464db173c0e387d91f0426d3bd256d",
};

pub const INSTRUCT: TestModel = TestModel {
    file: "qwen2.5-0.5b-instruct-q4_k_m.gguf",
    source: "Qwen/Qwen2.5-0.5B-Instruct-GGUF/resolve/9217f5db79a29953eb74d5343926648285ec7e67/qwen2.5-0.5b-instruct-q4_k_m.gguf",
    size: 491_400_032,
    sha256: "74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db",
};

pub const BGE_SMALL: TestModel = TestModel {
    file: "bge-small-en-v1.5-f16.gguf",
    source: "ggml-org/models-moved/resolve/499bc8821c6b12b4e53c5bffcb21ec206f212d81/bert-bge-small/ggml-model-f16.gguf",
    size: 67_308_128,
    sha256: "f0b2fef971e8366438bfd2d9aefea1b0115919389448806d290237f638bae999",
};

pub const EMBEDDING_GEMMA: TestModel = TestModel {
    file: "embeddinggemma-300M-Q8_0.gguf",
    source: "ggml-org/embeddinggemma-300M-GGUF/resolve/0f741b5a6585bd53aeb15cd1372c56f2a0f65e12/embeddinggemma-300M-Q8_0.gguf",
    size: 333_590_944,
    sha256: "b5ce9d77a3fc4b3b39ccb5643c36777911cc4eb46a66962eadfa3f5f60490d63",
};

pub const VISION: TestModel = TestModel {
    file: "SmolVLM-500M-Instruct-Q8_0.gguf",
    source: "ggml-org/SmolVLM-500M-Instruct-GGUF/resolve/72e986006ef53e37cdd3f6d4241c90b0f01df376/SmolVLM-500M-Instruct-Q8_0.gguf",
    size: 436_806_912,
    sha256: "9d4612de6a42214499e301494a3ecc2be0abdd9de44e663bda63f1152fad1bf4",
};

pub const VISION_PROJECTOR: TestModel = TestModel {
    file: "mmproj-SmolVLM-500M-Instruct-Q8_0.gguf",
    source: "ggml-org/SmolVLM-500M-Instruct-GGUF/resolve/72e986006ef53e37cdd3f6d4241c90b0f01df376/mmproj-SmolVLM-500M-Instruct-Q8_0.gguf",
    size: 108_783_360,
    sha256: "d1eb8b6b23979205fdf63703ed10f788131a3f812c7b1f72e0119d5d81295150",
};

pub const QWEN35: TestModel = TestModel {
    file: "Qwen3.5-0.8B-Q4_0.gguf",
    source: "ggml-org/Qwen3.5-0.8B-GGUF/resolve/1c0b5292de5ccd62235595d1557c0d70d46c3d9d/Qwen3.5-0.8B-Q4_0.gguf",
    size: 563_036_064,
    sha256: "57d1997790d1744fba5b40a7317df71ea5e2acee28c47e78f0cce39c0703f8cf",
};

pub const QWEN35_PROJECTOR: TestModel = TestModel {
    file: "mmproj-Qwen3.5-0.8B-Q8_0.gguf",
    source: "ggml-org/Qwen3.5-0.8B-GGUF/resolve/1c0b5292de5ccd62235595d1557c0d70d46c3d9d/mmproj-Qwen3.5-0.8B-Q8_0.gguf",
    size: 115_923_616,
    sha256: "6c956be1be0cedf25f0c0452c0ec3d084608a5207ffca064f28ced88ace4d84d",
};

pub const STORIES_MOE: TestModel = TestModel {
    file: "stories15M_MOE-F16.gguf",
    source: "ggml-org/stories15M_MOE/resolve/b6dd737497465570b5f5e962dbc9d9454ed1e0eb/stories15M_MOE-F16.gguf",
    size: 73_466_432,
    sha256: "1240dfc1957df9f3550dd6c1d9e64b466fc2f452d8bc34bd4e45e1a1e2ca6055",
};

pub const SHAKESPEARE_LORA: TestModel = TestModel {
    file: "moe_shakespeare15M.gguf",
    source: "ggml-org/stories15M_MOE/resolve/b6dd737497465570b5f5e962dbc9d9454ed1e0eb/moe_shakespeare15M.gguf",
    size: 16_364_896,
    sha256: "d1e0617d7e10de960639d18a4620ec8c6bb56343f45692830d3634a1a3e1fe1a",
};

/// Lets one model test run at a time: they measure latencies and use every core.
pub fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

impl TestModel {
    /// The local file, downloaded when it is missing or incomplete.
    pub fn path(&self) -> PathBuf {
        let directory = target_directory().join("tmp/models");
        let path = directory.join(self.file);
        if fs::metadata(&path).is_ok_and(|data| data.len() == self.size) {
            return path;
        }
        fs::create_dir_all(&directory).expect("create the model directory");
        let mut curl = Command::new("curl");
        curl.args(["--fail", "--location", "--silent", "--show-error"]);
        curl.args(["--continue-at", "-"]);
        if self.size > CAPPED_ABOVE {
            curl.args(["--limit-rate", "2M"]);
        }
        let status = curl
            .arg("--output")
            .arg(&path)
            .arg(format!("https://huggingface.co/{}", self.source))
            .status()
            .expect("run curl");
        assert!(status.success(), "downloading {} failed", self.file);
        let actual = sha256(&path);
        if actual != self.sha256 {
            let _ = fs::remove_file(&path);
            panic!("{} has the SHA-256 {actual}", self.file);
        }
        path
    }
}

/// The cargo target directory this test binary was built into.
fn target_directory() -> PathBuf {
    let binary = std::env::current_exe().expect("the test binary's path");
    binary
        .ancestors()
        .find(|directory| directory.join(".rustc_info.json").is_file())
        .expect("cargo's target directory")
        .to_owned()
}

fn sha256(path: &Path) -> String {
    let mut file = fs::File::open(path).expect("open the model");
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let count = file.read(&mut buffer).expect("read the model");
        if count == 0 {
            return format!("{:x}", hasher.finalize());
        }
        hasher.update(&buffer[..count]);
    }
}
