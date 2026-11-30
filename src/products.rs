use crate::{common::*, content};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};
pub fn video_facts(path: &Path) -> Result<Value> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
        ])
        .arg(path)
        .output()?;
    ensure(out.status.success(), "film probe failed")?;
    let p: Value = serde_json::from_slice(&out.stdout)?;
    let duration = s(&p["format"]["duration"])
        .parse::<f64>()
        .unwrap_or(f64::NAN);
    let video: Vec<_> = arr(&p["streams"])
        .iter()
        .filter(|s| s["codec_type"] == "video")
        .collect();
    let audio: Vec<_> = arr(&p["streams"])
        .iter()
        .filter(|s| s["codec_type"] == "audio")
        .collect();
    ensure(
        duration.is_finite()
            && duration >= 1.
            && video.len() == 1
            && video[0]["width"].as_u64().unwrap_or(0) >= 640
            && video[0]["height"].as_u64().unwrap_or(0) >= 360,
        "invalid film video stream",
    )?;
    ensure(
        !audio.is_empty()
            && audio.iter().all(|s| {
                s["sample_rate"]
                    .as_str()
                    .and_then(|n| n.parse::<u64>().ok())
                    .unwrap_or(0)
                    > 0
                    && s["channels"].as_u64().unwrap_or(0) > 0
            }),
        "film lacks narration stream",
    )?;
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-xerror", "-threads", "1", "-i"])
        .arg(path)
        .args(["-f", "null", "-"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()?;
    ensure(status.status.success(), "film cannot decode completely")?;
    Ok(
        json!({"duration_seconds":duration,"width":video[0]["width"],"height":video[0]["height"],"video_codec":video[0]["codec_name"],"audio_codec":audio[0]["codec_name"]}),
    )
}
fn image_error(e: image::ImageError) -> Error {
    Error::Invalid(format!("image processing failed: {e}"))
}
fn contact(
    paths: &[std::path::PathBuf],
    dest: &Path,
    columns: u32,
    cell: (u32, u32),
) -> Result<()> {
    use image::GenericImage;
    let rows = (paths.len() as u32 + columns - 1) / columns;
    let mut sheet =
        image::RgbImage::from_pixel(columns * cell.0, rows * cell.1, image::Rgb([229, 231, 235]));
    for (i, p) in paths.iter().enumerate() {
        let frame = image::open(p)
            .map_err(image_error)?
            .thumbnail(cell.0 - 20, cell.1 - 40)
            .to_rgb8();
        sheet
            .copy_from(
                &frame,
                (i as u32 % columns) * cell.0 + 10,
                (i as u32 / columns) * cell.1 + 30,
            )
            .map_err(image_error)?;
    }
    sheet.save(dest).map_err(image_error)
}
fn report(output: &Path, kind: &str, artifacts: &[Value], status: &str) -> Result<()> {
    let name = format!("{kind}.json");
    let path = confined(output, &name)?;
    confined(output, &format!("{name}.tmp"))?;
    write(
        &path,
        &json!({"schema":if kind=="pdfs"{"mathesis.paper-pdf-check.v1"}else{"mathesis.paper-video-check.v1"},
            "status":status,"artifacts":artifacts,"visual_review":"human/model inspection still required"}),
    )
}
pub fn inspect(root: &Path, output: &Path) -> Result<Value> {
    let root = root.canonicalize()?;
    let output = if output.is_absolute() {
        output.to_path_buf()
    } else {
        std::env::current_dir()?.join(output)
    };
    ensure(
        !output.starts_with(&root),
        "write inspection evidence outside paper",
    )?;
    if let Ok(metadata) = fs::symlink_metadata(&output) {
        ensure(
            metadata.is_dir(),
            "inspection output must not be a symlink or file",
        )?;
    }
    fs::create_dir_all(&output)?;
    let output = output.canonicalize()?;
    ensure(
        !output.starts_with(&root),
        "write inspection evidence outside paper",
    )?;
    // Clear report references before work begins; a failed retry must not
    // present a previous build's product report as this inspection's result.
    report(&output, "pdfs", &[], "partial")?;
    report(&output, "videos", &[], "partial")?;
    let m = read(&root.join("_site/mathesis-materials.json"))?;
    content::check_material_products(
        &m,
        &json!({"decision":if arr(&m["visualizations"]).is_empty(){"not_useful"}else{"built"}}),
    )?;
    let mut pdfs = Vec::new();
    for entry in walkdir::WalkDir::new(root.join("_site"))
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("pdf") {
            continue;
        }
        ensure(
            !entry.file_type().is_symlink() && path.canonicalize()?.starts_with(root.join("_site")),
            "unsafe PDF artifact",
        )?;
        let bytes = read_cap(path, 256 * 1024 * 1024)?;
        let document =
            lopdf::Document::load_mem(&bytes).map_err(|_| Error::Invalid("invalid PDF".into()))?;
        let pages = document.get_pages().len();
        ensure(pages > 0, "empty PDF")?;
        fn active(v: &lopdf::Object) -> bool {
            match v {
                lopdf::Object::Name(n) => {
                    [b"JavaScript".as_slice(), b"Launch", b"RichMedia"].contains(&n.as_slice())
                }
                lopdf::Object::Dictionary(d) => d.iter().any(|(k, v)| {
                    [b"JavaScript".as_slice(), b"Launch", b"RichMedia"].contains(&k.as_slice())
                        || active(v)
                }),
                lopdf::Object::Array(a) => a.iter().any(active),
                lopdf::Object::Stream(s) => s.dict.iter().any(|(k, v)| {
                    [b"JavaScript".as_slice(), b"Launch", b"RichMedia"].contains(&k.as_slice())
                        || active(v)
                }),
                _ => false,
            }
        }
        ensure(
            !document.objects.values().any(active),
            "unexpected active PDF content",
        )?;
        let text = cmd(&["pdftotext", &path.to_string_lossy(), "-"], None)?;
        let fonts = cmd(&["pdffonts", &path.to_string_lossy()], None)?;
        ensure(
            !fonts.contains("LastResort") && !text.contains("$$"),
            "placeholder font or raw display delimiters",
        )?;
        pdfs.push(json!({"path":path.strip_prefix(&root).unwrap().to_string_lossy(),"pages":pages,"bytes":bytes.len(),"sha256":sha(&bytes),"contacts":[]}));
        let index = pdfs.len() - 1;
        report(&output, "pdfs", &pdfs, "partial")?;
        let stem = path.file_stem().unwrap().to_string_lossy();
        if path.components().any(|c| c.as_os_str() == "slides") && !stem.contains("notes") {
            let prefix_name = format!("pdf-{}", index + 1);
            let pattern = regex::Regex::new(&format!(
                r"^{}-(?:[0-9]+|contact-[0-9]+)\.png$",
                regex::escape(&prefix_name)
            ))
            .unwrap();
            for e in fs::read_dir(&output)? {
                let e = e?;
                if e.file_type()?.is_file() && pattern.is_match(&e.file_name().to_string_lossy()) {
                    fs::remove_file(e.path())?;
                }
            }
            let prefix = output.join(&prefix_name);
            run(
                &[
                    "pdftoppm".into(),
                    "-scale-to".into(),
                    "850".into(),
                    "-png".into(),
                    path.to_string_lossy().into_owned(),
                    prefix.to_string_lossy().into_owned(),
                ],
                None,
            )?;
            let re = regex::Regex::new(&format!(r"^{}-[0-9]+\.png$", regex::escape(&prefix_name)))
                .unwrap();
            let mut images = fs::read_dir(&output)?
                .collect::<std::io::Result<Vec<_>>>()?
                .into_iter()
                .filter(|e| re.is_match(&e.file_name().to_string_lossy()))
                .map(|e| e.path())
                .collect::<Vec<_>>();
            images.sort();
            for (i, chunk) in images.chunks(6).enumerate() {
                let name = format!("{prefix_name}-contact-{}.png", i + 1);
                contact(chunk, &output.join(&name), 2, (860, 680))?;
                pdfs[index]["contacts"].as_array_mut().unwrap().push(
                    json!({"file":name,"pages":((i*6+1)..=(i*6+chunk.len())).collect::<Vec<_>>()}),
                );
                report(&output, "pdfs", &pdfs, "partial")?;
            }
        }
    }
    ensure(!pdfs.is_empty(), "missing reading/presentation PDFs")?;
    report(&output, "pdfs", &pdfs, "complete")?;
    let mut videos = Vec::new();
    for (n, v) in arr(&m["videos"]).iter().enumerate() {
        let base = s(&m["site_url"]);
        let url = s(&v["mp4_url"]);
        crate::publisher::media_url(base, url)?;
        let path = confined(
            &root.join("_site"),
            url.strip_prefix(base)
                .ok_or_else(|| Error::Invalid("film leaves site".into()))?,
        )?;
        let mut facts = video_facts(&path)?;
        let seconds = facts["duration_seconds"].as_f64().unwrap();
        let mut frames = Vec::new();
        let mut shots = Vec::new();
        for (i, fraction) in [0.12, 0.36, 0.60, 0.84].iter().enumerate() {
            let frame = output.join(format!("film-{}-{}.png", n + 1, i + 1));
            let at = seconds * fraction;
            run(
                &[
                    "ffmpeg".into(),
                    "-v".into(),
                    "error".into(),
                    "-threads".into(),
                    "1".into(),
                    "-ss".into(),
                    at.to_string(),
                    "-i".into(),
                    path.to_string_lossy().into_owned(),
                    "-frames:v".into(),
                    "1".into(),
                    "-y".into(),
                    frame.to_string_lossy().into_owned(),
                ],
                None,
            )?;
            shots.push(json!({"seconds":at,"file":frame.file_name().unwrap().to_string_lossy()}));
            frames.push(frame);
        }
        let name = format!("film-{}-contact.png", n + 1);
        contact(&frames, &output.join(&name), 2, (650, 410))?;
        facts["path"] = json!(path.strip_prefix(&root).unwrap().to_string_lossy());
        facts["bytes"] = json!(fs::metadata(&path)?.len());
        facts["sha256"] = json!(sha(&fs::read(&path)?));
        facts["shots"] = json!(shots);
        facts["contact"] = json!(name);
        videos.push(facts);
        report(&output, "videos", &videos, "partial")?;
    }
    report(&output, "videos", &videos, "complete")?;
    Ok(json!({"pdfs":pdfs.len(),"videos":videos.len(),"visual_review":"required"}))
}
