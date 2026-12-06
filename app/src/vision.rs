//! The vision model (optional): looks at a few frames of each highlight with CLIP (OpenAI's ViT-B/32 image
//! encoder, MIT licensed) to see how busy, flashy, grey (dead) or menu-like the screen is, and gives the keep
//! model a "visual fingerprint" of each play. It runs in a small helper process made only of official,
//! checksum-verified downloads (embeddable Python, ONNX Runtime, NumPy, the model), started after a game and
//! gone when it's done.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

use crate::addons::{download, extract, Setup};
use crate::settings::data_dir;
use crate::winutil::NO_WINDOW;

const WORKER_SOURCE: &str = include_str!("vision_worker.py");
const PROMPTS: &str = include_str!("vision_prompts.json"); // what the screen is compared with (see the worker)
fn dir() -> PathBuf { data_dir().join("vision") }
fn py_dir() -> PathBuf { dir().join("python") }
fn lib_dir() -> PathBuf { dir().join("lib") }
fn model() -> PathBuf { dir().join("clip-vit-b32-vision-quantized.onnx") }
const OLD_MODEL: &str = "mobilenetv2-12.onnx"; // the model before 1.21.4, removed once CLIP is in
fn worker() -> PathBuf { dir().join("worker.py") }

const FILES: [(&str, &[&str], &str); 4] = [
    ("python", &["https://www.python.org/ftp/python/3.13.17/python-3.13.17-embed-amd64.zip"], "9e35319bffedab8b36ad44d8f377cb4f1733bcec257a0b6d04d94f01486ddb38"),
    ("onnxruntime", &["https://files.pythonhosted.org/packages/6f/ee/a776ccc71ba54de3739c20c7c815d9695c55db1d08e2b3c621452676c23f/onnxruntime-1.32.0-cp313-cp313-win_amd64.whl"],
     "c7f9aa98036ba2a47aa041a4a8c6d0a1f7bfe1bde44c131dcd15ce334f2f148d"),
    ("numpy", &["https://files.pythonhosted.org/packages/45/74/bb9161943fb65caf24e4bb04c788f5c7815e6cb78ac595e7f46781033c82/numpy-2.5.5-cp313-cp313-win_amd64.whl"],
     "e0608d1585557b68dcb6a70a41654f7536567960afad79d91752d2863b242b68"),
    ("model", &["https://huggingface.co/Xenova/clip-vit-base-patch32/resolve/6b7c523703ae26e39be4b03774966f8571c7f523/onnx/vision_model_quantized.onnx"],
     "583fd1110a514667812fee7d684952aaf82a99b959760c8d7dca7e0ab9839299"),
];

pub fn ready() -> bool {
    py_dir().join("python.exe").exists() && lib_dir().join("onnxruntime").is_dir() && lib_dir().join("numpy").is_dir() && model().exists()
}

fn write_worker() {
    for (path, body) in [(worker(), WORKER_SOURCE), (dir().join("prompts.json"), PROMPTS)] {
        let cur = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
        if cur != body.replace("\r\n", "\n") { let _ = std::fs::write(&path, body); }
    }
}

/// Download the helper (about 130 MB, once; 89 MB of it is the model).
pub fn install(s: &Setup) -> Result<(), String> {
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    let steps = [(0.0, 0.2), (0.2, 0.5), (0.5, 0.75), (0.75, 1.0)];
    for ((key, urls, sha), (a, b)) in FILES.iter().zip(steps) {
        let tmp = dir().join(format!("{key}.download"));
        let prog = |p: f64| s.progress(a + p * (b - a));
        if *key == "model" {
            if model().exists() { continue; }
            download(urls, sha, &tmp, &prog)?;
            std::fs::rename(&tmp, model()).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(dir().join(OLD_MODEL));
            continue;
        }
        let target = if *key == "python" { py_dir() } else { lib_dir().join(key) };
        if target.exists() { continue; }
        download(urls, sha, &tmp, &prog)?;
        if *key == "python" {
            let t = dir().join("python.tmp");
            let _ = std::fs::remove_dir_all(&t);
            extract(&tmp, &t, &|_| true, "")?;
            // let it find the libraries
            let pth = std::fs::read_dir(&t).map_err(|e| e.to_string())?.flatten().map(|e| e.path())
                .find(|p| p.file_name().map_or(false, |n| { let n = n.to_string_lossy(); n.starts_with("python3") && n.ends_with("._pth") }))
                .ok_or("no ._pth file in the embeddable Python")?;
            let body = std::fs::read_to_string(&pth).map_err(|e| e.to_string())?;
            std::fs::write(&pth, body + "\n..\\lib\n").map_err(|e| e.to_string())?;
            std::fs::rename(&t, py_dir()).map_err(|e| e.to_string())?;
        } else {
            let t = dir().join("lib.tmp");
            let _ = std::fs::remove_dir_all(&t);
            extract(&tmp, &t, &|n| matches!(n.split('/').next(), Some("onnxruntime" | "numpy" | "numpy.libs")), "")?;
            std::fs::create_dir_all(lib_dir()).map_err(|e| e.to_string())?;
            for e in std::fs::read_dir(&t).map_err(|e| e.to_string())?.flatten() {
                let to = lib_dir().join(e.file_name());
                if !to.exists() { std::fs::rename(e.path(), to).map_err(|e| e.to_string())?; }
            }
            let _ = std::fs::remove_dir_all(&t);
        }
        let _ = std::fs::remove_file(&tmp);
    }
    write_worker();
    Ok(())
}

/// Run the helper on items {id, path, start, key}: {id: {emb, motion, flash, color}}. Low priority, so a
/// running game (or anything else) always comes first.
#[cfg(test)]
mod tests {
    /// The real helper (as installed for this user) on a clip named by CLIPCO_VISION_TEST.
    #[test]
    #[ignore]
    fn sees_a_clip() {
        let Ok(path) = std::env::var("CLIPCO_VISION_TEST") else { return };
        let ff = crate::core::find_ffmpeg().unwrap();
        let r = super::analyze(&ff, &[("a".into(), path.into(), 0.0, 3.0)]);
        println!("{}", serde_json::to_string(&r["a"]["motion"]).unwrap());
        assert_eq!(r["a"]["emb"].as_array().unwrap().len(), 128);
        assert_eq!(r["a"]["model"], "clip-b32");
    }
}

pub fn analyze(ffmpeg: &Path, items: &[(String, PathBuf, f64, f64)]) -> HashMap<String, Value> {
    if !ready() || items.is_empty() { return HashMap::new(); }
    write_worker();
    let stamp = (crate::capture::now() * 1000.0) as u64;
    let (job, out) = (dir().join(format!("job-{stamp}.json")), dir().join(format!("out-{stamp}.json")));
    let body = json!({"ffmpeg": ffmpeg, "model": model(), "items": items.iter().map(|(id, p, s, k)| json!({"id": id, "path": p, "start": s, "key": k})).collect::<Vec<_>>()});
    let res = (|| {
        std::fs::write(&job, body.to_string()).ok()?;
        // one or two threads: NumPy's math library otherwise sets aside a buffer for every CPU thread
        let mut child = std::process::Command::new(py_dir().join("python.exe")).args(["-I"]).arg(worker()).arg(&job).arg(&out)
            .env("OPENBLAS_NUM_THREADS", "1").env("OMP_NUM_THREADS", "2").env("MKL_NUM_THREADS", "1")
            .current_dir(dir()).creation_flags(NO_WINDOW | 0x4000).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().ok()?;
        let mut stderr = child.stderr.take();
        let err = std::thread::spawn(move || { let mut s = String::new(); if let Some(e) = stderr.as_mut() { let _ = std::io::Read::read_to_string(e, &mut s); } s });
        // "progress <done> <of>" lines, for the progress bar
        if let Some(o) = child.stdout.take() {
            for line in std::io::BufRead::lines(std::io::BufReader::new(o)).map_while(Result::ok) {
                let mut w = line.split_whitespace().skip(1).filter_map(|v| v.parse::<f64>().ok());
                if let (Some(d), Some(n)) = (w.next(), w.next()) { if n > 0.0 { crate::progress::report(d / n); } }
            }
        }
        let status = child.wait().ok()?;
        let err_text = err.join().unwrap_or_default();
        if !status.success() {
            eprintln!("vision worker failed ({status}): {}", err_text.trim());
            return None;
        }
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&out).ok()?).ok()?;
        Some(v["items"].as_object()?.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
    })();
    let _ = std::fs::remove_file(&job);
    let _ = std::fs::remove_file(&out);
    res.unwrap_or_default()
}
