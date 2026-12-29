use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::{Emitter, Manager};

use crate::util::{
    canonicalize_path, ensure_safe_ffmpeg_output, ffmpeg_command, ffprobe_command,
    hash_path_xxh3, replace_with_temp, resolve_hardware_h264_encoder,
};

// Same-file applies must never hand ffmpeg its own input as output.
fn same_file(input: &Path, output: &Path) -> bool {
    match (std::fs::canonicalize(input), std::fs::canonicalize(output)) {
        (Ok(a), Ok(b)) => a == b,
        _ => input == output,
    }
}

// Explicit muxer lets the staging file live next to the source without a media extension.
fn muxer_for_ext(ext: &str) -> Option<&'static str> {
    match ext {
        "mp4" | "m4v" => Some("mp4"),
        "mov" => Some("mov"),
        "mkv" => Some("matroska"),
        "webm" => Some("webm"),
        "avi" | "divx" => Some("avi"),
        "wmv" | "asf" => Some("asf"),
        "mpg" | "mpeg" => Some("mpeg"),
        "ts" | "m2ts" | "mts" => Some("mpegts"),
        "flv" => Some("flv"),
        "3gp" => Some("3gp"),
        _ => None,
    }
}

fn in_place_temp(input: &Path) -> (PathBuf, Option<&'static str>) {
    let parent = input
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let ext = input
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let unique = hash_path_xxh3(&format!("{}:{nanos}", input.display()));
    let muxer = muxer_for_ext(&ext);
    let name = if muxer.is_some() {
        format!("{stem}.vyu-tmp-{unique}")
    } else {
        format!("{stem}.vyu-tmp-{unique}.{ext}")
    };
    (parent.join(name), muxer)
}

fn backup_root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed to resolve app data dir: {e}"))?
        .join("backups"))
}

fn is_rejected_remote_backup_dir(dir: &str) -> bool {
    let trimmed = dir.trim();
    if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("smb:")
        || lower.starts_with("file:")
        || lower.starts_with("http:")
        || lower.starts_with("https:")
        || lower.starts_with("ftp:")
}

fn resolve_backup_root(app: &tauri::AppHandle, custom: Option<&str>) -> Result<PathBuf, String> {
    match custom.map(str::trim).filter(|dir| !dir.is_empty()) {
        Some(dir) if is_rejected_remote_backup_dir(dir) => {
            Err("Custom backup folder must be a local path".to_string())
        }
        Some(dir) => Ok(PathBuf::from(dir)),
        None => backup_root(app),
    }
}

fn backup_dir(app: &tauri::AppHandle, custom: Option<&str>) -> Result<PathBuf, String> {
    let dir = resolve_backup_root(app, custom)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed to create backups dir: {e}"))?;
    Ok(dir)
}

fn backup_file_name(source: &Path) -> String {
    let hash = hash_path_xxh3(&source.to_string_lossy());
    let ext = source.extension().and_then(|e| e.to_str()).unwrap_or("bak");
    format!("{hash}.{ext}")
}

fn backup_path_for(
    app: &tauri::AppHandle,
    source: &Path,
    custom: Option<&str>,
) -> Result<PathBuf, String> {
    Ok(resolve_backup_root(app, custom)?.join(backup_file_name(source)))
}

fn unique_temp(dir: &Path, tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    dir.join(format!(".{tag}-{nanos}"))
}

fn is_text_subtitle_codec(codec: &str) -> bool {
    matches!(
        codec,
        "ass"
            | "ssa"
            | "subrip"
            | "srt"
            | "webvtt"
            | "mov_text"
            | "microdvd"
            | "subviewer"
            | "subviewer1"
            | "vplayer"
            | "sami"
            | "realtext"
            | "jacosub"
            | "mpl2"
            | "pjs"
            | "stl"
            | "text"
    )
}

fn probe_subtitle_codecs(path: &str) -> Vec<String> {
    ffprobe_command()
        .args([
            "-v",
            "error",
            "-select_streams",
            "s",
            "-show_entries",
            "stream=codec_name",
            "-of",
            "csv=p=0",
            path,
        ])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|stdout| {
            stdout
                .lines()
                .map(|line| line.trim().trim_end_matches(',').to_ascii_lowercase())
                .filter(|codec| !codec.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Map subrip/ass/etc. into containers that accept them. For text-only
/// containers, bitmap subtitles are skipped rather than failing the edit.
fn subtitle_stream_args(target_ext: &str, codecs: &[String]) -> Vec<String> {
    let mut args = Vec::new();
    match target_ext {
        "mp4" | "m4v" | "mov" | "3gp" => {
            let mut mapped = 0;
            for (index, codec) in codecs.iter().enumerate() {
                if is_text_subtitle_codec(codec) {
                    args.push("-map".into());
                    args.push(format!("0:s:{index}"));
                    mapped += 1;
                }
            }
            if mapped > 0 {
                args.extend(["-c:s".into(), "mov_text".into()]);
            }
        }
        "mkv" => {
            let mut out_index = 0;
            for (index, codec) in codecs.iter().enumerate() {
                let codec_arg = if matches!(
                    codec.as_str(),
                    "subrip"
                        | "ass"
                        | "ssa"
                        | "dvd_subtitle"
                        | "dvb_subtitle"
                        | "hdmv_pgs_subtitle"
                ) {
                    "copy"
                } else if is_text_subtitle_codec(codec) {
                    "srt"
                } else {
                    continue;
                };
                args.push("-map".into());
                args.push(format!("0:s:{index}"));
                args.push(format!("-c:s:{out_index}"));
                args.push(codec_arg.into());
                out_index += 1;
            }
        }
        "webm" => {
            let mut mapped = 0;
            for (index, codec) in codecs.iter().enumerate() {
                if is_text_subtitle_codec(codec) {
                    args.push("-map".into());
                    args.push(format!("0:s:{index}"));
                    mapped += 1;
                }
            }
            if mapped > 0 {
                args.extend(["-c:s".into(), "webvtt".into()]);
            }
        }
        _ => {}
    }
    args
}

fn probe_duration_us(path: &str) -> f64 {
    ffprobe_command()
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
            path,
        ])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse::<f64>().ok())
        .map(|secs| secs * 1_000_000.0)
        .unwrap_or(0.0)
}

fn geometry_filters(
    rotation: f64,
    flipped: bool,
    flipped_vertical: bool,
    [crop_left, crop_top, crop_right, crop_bottom]: [f64; 4],
    width: u32,
    height: u32,
) -> Result<Vec<String>, String> {
    let mut filters: Vec<String> = Vec::new();

    let rot = ((rotation % 360.0) + 360.0) % 360.0;
    if flipped {
        filters.push("hflip".into());
    }
    if flipped_vertical {
        filters.push("vflip".into());
    }

    if (rot - 90.0).abs() < 1e-8 {
        filters.push("transpose=1".into());
    } else if (rot - 180.0).abs() < 1e-8 || (rot + 180.0).abs() < 1e-8 {
        filters.push("transpose=1,transpose=1".into());
    } else if (rot - 270.0).abs() < 1e-8 || (rot + 90.0).abs() < 1e-8 {
        filters.push("transpose=2".into());
    } else if rot > 0.0 {
        let rad = rot * std::f64::consts::PI / 180.0;
        // Round outward to even dimensions for 4:2:0 encoders.
        filters.push(format!(
            "rotate={rad}:ow=ceil(rotw({rad})/2)*2:oh=ceil(roth({rad})/2)*2:c=black@0"
        ));
    }

    // Crop in the displayed coordinate system, after flips and rotation.
    if crop_left > 0.0 || crop_top > 0.0 || crop_right > 0.0 || crop_bottom > 0.0 {
        let w = 1.0 - crop_left - crop_right;
        let h = 1.0 - crop_top - crop_bottom;
        if width == 0 || height == 0 || w <= 0.0 || h <= 0.0 {
            return Err("Crop area is too small".into());
        }
        filters.push(format!(
            "crop=round(iw*{w}):round(ih*{h}):round(iw*{crop_left}):round(ih*{crop_top})"
        ));
    }

    Ok(filters)
}

/// Edit export
#[tauri::command]
pub async fn export_edited_media(
    app: tauri::AppHandle,
    path: String,
    output_path: String,
    brightness: f64,
    contrast: f64,
    saturation: f64,
    hue: f64,
    rotation: f64,
    flipped: bool,
    flipped_vertical: bool,
    crop_left: f64,
    crop_top: f64,
    crop_right: f64,
    crop_bottom: f64,
    width: u32,
    height: u32,
    quality: String,
    gpu_encoding: bool,
    hardware_encoder: Option<String>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let input = PathBuf::from(&path);
        if !input.exists() {
            return Err("Source file does not exist".into());
        }
        ensure_safe_ffmpeg_output(Path::new(&output_path))?;

        let mut filters = geometry_filters(
            rotation,
            flipped,
            flipped_vertical,
            [crop_left, crop_top, crop_right, crop_bottom],
            width,
            height,
        )?;

        // CSS applies brightness(), contrast(), saturate(), then hue-rotate(),
        // clamping between each. Reproduce that sequence in sRGB.
        let bright = brightness.max(0.0);
        if (bright - 1.0).abs() > 0.01 {
            let expr = format!("clip(val*{bright:.4},0,255)");
            filters.push(format!("lutrgb=r='{expr}':g='{expr}':b='{expr}'"));
        }

        let contrast = contrast.max(0.0);
        if (contrast - 1.0).abs() > 0.01 {
            let expr = format!("clip((val-127.5)*{contrast:.4}+127.5,0,255)");
            filters.push(format!("lutrgb=r='{expr}':g='{expr}':b='{expr}'"));
        }

        let sat = saturation.max(0.0);
        if (sat - 1.0).abs() > 0.01 {
            let s = sat;
            let m = [
                [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s],
                [0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s],
                [0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s],
            ];
            filters.push(format!(
                "colorchannelmixer=rr={:.6}:rg={:.6}:rb={:.6}:gr={:.6}:gg={:.6}:gb={:.6}:br={:.6}:bg={:.6}:bb={:.6}",
                m[0][0], m[0][1], m[0][2],
                m[1][0], m[1][1], m[1][2],
                m[2][0], m[2][1], m[2][2],
            ));
        }

        if hue.abs() > 0.01 {
            let (sin, cos) = hue.to_radians().sin_cos();
            let m = [
                [
                    0.213 + cos * 0.787 - sin * 0.213,
                    0.715 - cos * 0.715 - sin * 0.715,
                    0.072 - cos * 0.072 + sin * 0.928,
                ],
                [
                    0.213 - cos * 0.213 + sin * 0.143,
                    0.715 + cos * 0.285 + sin * 0.140,
                    0.072 - cos * 0.072 - sin * 0.283,
                ],
                [
                    0.213 - cos * 0.213 - sin * 0.787,
                    0.715 - cos * 0.715 + sin * 0.715,
                    0.072 + cos * 0.928 + sin * 0.072,
                ],
            ];
            filters.push(format!(
                "colorchannelmixer=rr={:.6}:rg={:.6}:rb={:.6}:gr={:.6}:gg={:.6}:gb={:.6}:br={:.6}:bg={:.6}:bb={:.6}",
                m[0][0], m[0][1], m[0][2],
                m[1][0], m[1][1], m[1][2],
                m[2][0], m[2][1], m[2][2],
            ));
        }

        let filter_arg = filters.join(",");
        let output = PathBuf::from(&output_path);
        let in_place = same_file(&input, &output);
        let (write_path, muxer) = if in_place {
            in_place_temp(&input)
        } else {
            (output, None)
        };
        ensure_safe_ffmpeg_output(&write_path)?;

        let input_str = input.to_string_lossy().to_string();
        let write_str = write_path.to_string_lossy().to_string();
        let duration_us = probe_duration_us(&input_str);
        let (encoder_preset, encoder_crf) = match quality.to_ascii_lowercase().as_str() {
            "fast" => ("fast", "28"),
            "quality" => ("slow", "18"),
            "lossless" => ("veryslow", "0"),
            _ => ("medium", "23"),
        };
        let source_ext = input
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let target_ext = if in_place {
            source_ext.as_str()
        } else {
            write_path.extension().and_then(|ext| ext.to_str()).unwrap_or("")
        }
        .to_ascii_lowercase();
        let hardware_encoder = if gpu_encoding && target_ext != "webm" {
            resolve_hardware_h264_encoder(hardware_encoder.as_deref())
        } else {
            None
        };
        let subtitle_args = subtitle_stream_args(&target_ext, &probe_subtitle_codecs(&input_str));
        let has_subtitle_args = !subtitle_args.is_empty();

        let run = |copy_audio: bool,
                   hardware: Option<&'static str>,
                   include_subtitles: bool|
         -> Result<(bool, String), String> {
            let mut cmd = ffmpeg_command();
            cmd.args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-i",
                &input_str,
            ]);
            cmd.args(["-map", "0:v:0", "-map", "0:a?"]);
            if include_subtitles {
                cmd.args(&subtitle_args);
            }
            let needs_encode = !filters.is_empty() || target_ext != source_ext;
            if needs_encode {
                if !filters.is_empty() {
                    cmd.args(["-vf", &filter_arg]);
                }
                if target_ext == "webm" {
                    cmd.args(["-c:v", "libvpx-vp9", "-crf", encoder_crf, "-b:v", "0"]);
                } else if let Some(encoder) = hardware {
                    cmd.args(["-c:v", encoder]);
                    match encoder {
                        "h264_nvenc" => {
                            cmd.args(["-preset", "p5", "-rc", "vbr", "-cq", encoder_crf]);
                        }
                        "h264_qsv" => {
                            cmd.args(["-global_quality", encoder_crf]);
                        }
                        "h264_amf" => {
                            cmd.args(["-qp_i", encoder_crf, "-qp_p", encoder_crf]);
                        }
                        _ => {}
                    }
                } else {
                    cmd.args(["-c:v", "libx264", "-preset", encoder_preset]);
                    cmd.args(["-crf", encoder_crf]);
                }
            } else {
                cmd.args(["-c:v", "copy"]);
            }
            if target_ext == "webm" {
                cmd.args(["-c:a", "libopus"]);
            } else if copy_audio {
                cmd.args(["-c:a", "copy"]);
            }
            if let Some(muxer) = muxer {
                cmd.args(["-f", muxer]);
            }
            cmd.args(["-progress", "pipe:1", "-nostats"])
                .arg(&write_str)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());

            let mut child = cmd
                .spawn()
                .map_err(|e| format!("Failed to start ffmpeg: {e}"))?;

            let stderr = child.stderr.take();
            let stderr_thread = std::thread::spawn(move || {
                let mut buf = String::new();
                if let Some(mut pipe) = stderr {
                    let _ = std::io::Read::read_to_string(&mut pipe, &mut buf);
                }
                buf
            });

            if let Some(stdout) = child.stdout.take() {
                let reader = std::io::BufReader::new(stdout);
                for line in reader.lines().flatten() {
                    if let Some(value) = line.strip_prefix("out_time_us=") {
                        if let Ok(us) = value.trim().parse::<f64>() {
                            if duration_us > 0.0 {
                                let pct =
                                    ((us / duration_us) * 100.0).clamp(0.0, 99.0) as u32;
                                let _ = app.emit("edit-apply-progress", pct);
                            }
                        }
                    }
                }
            }

            let status = child
                .wait()
                .map_err(|e| format!("Failed to wait for ffmpeg: {e}"))?;
            let stderr = stderr_thread.join().ok().unwrap_or_default();
            Ok((status.success(), stderr))
        };

        let (first_ok, _) = run(true, hardware_encoder, true)?;

        if !first_ok {
            let _ = app.emit("edit-apply-progress", 0u32);
            let (fallback_ok, fallback_err) = run(false, hardware_encoder, true)?;
            if !fallback_ok {
                let (last_ok, last_err) = if hardware_encoder.is_some() {
                    let (software_ok, software_err) = run(false, None, true)?;
                    if software_ok {
                        (true, String::new())
                    } else if has_subtitle_args {
                        run(false, None, false)?
                    } else {
                        (false, software_err)
                    }
                } else if has_subtitle_args {
                    run(false, None, false)?
                } else {
                    (false, fallback_err)
                };
                if !last_ok {
                    let _ = std::fs::remove_file(&write_path);
                    return Err(last_err.trim().to_string());
                }
            }
        }

        if in_place {
            if let Err(e) = replace_with_temp(&write_path, &input) {
                let _ = std::fs::remove_file(&write_path);
                return Err(e);
            }
        }
        // The UI may restore the original mtime after an edit, and an edit can
        // even keep the same byte size. Drop old cache entries for the written
        // path instead of relying on the key alone.
        let _ =
            crate::commands::display::invalidate_display_cache_for_path(&app, &path);
        let _ =
            crate::commands::thumbnail::invalidate_thumbnail_cache_for_path(&app, &path);
        if !in_place {
            let _ = crate::commands::display::invalidate_display_cache_for_path(
                &app,
                &output_path,
            );
            let _ = crate::commands::thumbnail::invalidate_thumbnail_cache_for_path(
                &app,
                &output_path,
            );
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("Thread join error: {e}"))?
}

/// Backup source
#[tauri::command]
pub async fn backup_file(
    app: tauri::AppHandle,
    source: String,
    custom_backup_dir: Option<String>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let source_path = canonicalize_path(&source)?;
        let dir = backup_dir(&app, custom_backup_dir.as_deref())?;
        let backup_path = dir.join(backup_file_name(&source_path));
        if backup_path.exists() {
            return Ok(backup_path.to_string_lossy().to_string());
        }

        let temp = unique_temp(&dir, "vyu-backup");
        std::fs::copy(&source_path, &temp).map_err(|e| format!("Failed to backup file: {e}"))?;
        if let Err(e) = std::fs::rename(&temp, &backup_path) {
            let _ = std::fs::remove_file(&temp);
            return Err(format!("Failed to store backup: {e}"));
        }
        Ok(backup_path.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| format!("Thread join error: {e}"))?
}

#[tauri::command]
pub async fn get_backup_path(
    app: tauri::AppHandle,
    source: String,
    custom_backup_dir: Option<String>,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let source_path = canonicalize_path(&source)?;
        let backup_path = backup_path_for(&app, &source_path, custom_backup_dir.as_deref())?;
        Ok(backup_path
            .exists()
            .then(|| backup_path.to_string_lossy().to_string()))
    })
    .await
    .map_err(|e| format!("Thread join error: {e}"))?
}

#[tauri::command]
pub async fn clear_backups(
    app: tauri::AppHandle,
    custom_backup_dir: Option<String>,
) -> Result<u64, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = resolve_backup_root(&app, custom_backup_dir.as_deref())?;
        if !dir.exists() {
            return Ok(0);
        }
        // Another app's file in a custom folder could have the same kind of name,
        // so those go to the recycle bin, where they can be recovered.
        let is_custom = backup_root(&app).map_or(true, |root| root != dir);

        let entries =
            std::fs::read_dir(&dir).map_err(|e| format!("Failed to read backups: {e}"))?;
        let mut freed = 0u64;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            // Custom backup folders may contain unrelated files; only remove
            // names produced by backup_file_name (16-char xxh3 hash + extension).
            let is_backup = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .map_or(false, |stem| {
                    stem.len() == 16 && stem.chars().all(|c| c.is_ascii_hexdigit())
                });
            if !is_backup {
                continue;
            }
            let size = entry.metadata().map_or(0, |meta| meta.len());
            let removed = if is_custom {
                crate::commands::file_ops::trash_file_inner(&path).is_ok()
            } else {
                std::fs::remove_file(&path).is_ok()
            };
            if removed {
                freed = freed.saturating_add(size);
            }
        }
        Ok(freed)
    })
    .await
    .map_err(|e| format!("Thread join error: {e}"))?
}

#[tauri::command]
pub async fn restore_backup(
    app: tauri::AppHandle,
    path: String,
    custom_backup_dir: Option<String>,
) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let target = canonicalize_path(&path)?;
        let backup_path = backup_path_for(&app, &target, custom_backup_dir.as_deref())?;
        if !backup_path.exists() {
            return Ok(false);
        }

        let parent = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let temp = unique_temp(parent, "vyu-restore");
        std::fs::copy(&backup_path, &temp)
            .map_err(|e| format!("Failed to stage restored file: {e}"))?;
        if let Err(e) = replace_with_temp(&temp, &target) {
            let _ = std::fs::remove_file(&temp);
            return Err(e);
        }
        let _ = std::fs::remove_file(&backup_path);
        Ok(true)
    })
    .await
    .map_err(|e| format!("Thread join error: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_crop_follows_flip_and_rotation() {
        let crop = [0.25, 0.125, 0.25, 0.125];
        let filters = geometry_filters(90.0, true, false, crop, 1280, 160).unwrap();
        assert_eq!(
            filters,
            [
                "hflip",
                "transpose=1",
                "crop=round(iw*0.5):round(ih*0.75):round(iw*0.25):round(ih*0.125)"
            ]
        );
        let custom = geometry_filters(89.5, false, true, crop, 160, 1280).unwrap();
        assert_eq!(custom[0], "vflip");
        assert!(custom[1].contains("ow=ceil(rotw("));
        assert!(custom[1].contains("oh=ceil(roth("));
        assert_eq!(custom[2], filters[2]);
        assert!(geometry_filters(0.0, false, false, [0.5; 4], 100, 100).is_err());
    }

    #[test]
    fn same_file_matches_identical_paths() {
        assert!(same_file(Path::new("clip.mp4"), Path::new("clip.mp4")));
        assert!(!same_file(Path::new("clip.mp4"), Path::new("other.mp4")));
    }

    #[test]
    fn staging_path_avoids_media_extension() {
        let (path, muxer) = in_place_temp(Path::new("clip.mp4"));
        assert_eq!(muxer, Some("mp4"));
        assert!(path.to_string_lossy().contains(".vyu-tmp-"));
        assert_ne!(path.extension().and_then(|e| e.to_str()), Some("mp4"));
    }

    #[test]
    fn unknown_extension_keeps_muxer_guess_from_extension() {
        let (path, muxer) = in_place_temp(Path::new("clip.xyz"));
        assert_eq!(muxer, None);
        assert_eq!(path.extension().and_then(|e| e.to_str()), Some("xyz"));
    }

    #[test]
    fn backup_name_is_stable_and_path_specific() {
        let a = backup_file_name(Path::new("C:\\media\\clip.mp4"));
        let b = backup_file_name(Path::new("C:\\media\\clip.mp4"));
        let c = backup_file_name(Path::new("C:\\media\\other.mp4"));
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.ends_with(".mp4"));
    }

    #[test]
    fn mp4_subtitles_map_only_text_streams_as_mov_text() {
        let codecs = vec![
            "subrip".to_string(),
            "hdmv_pgs_subtitle".to_string(),
            "ass".to_string(),
        ];
        assert_eq!(
            subtitle_stream_args("mp4", &codecs),
            vec![
                "-map",
                "0:s:0",
                "-map",
                "0:s:2",
                "-c:s",
                "mov_text"
            ]
        );
        assert!(subtitle_stream_args("mp4", &["hdmv_pgs_subtitle".to_string()]).is_empty());
    }

    #[test]
    fn mkv_subtitles_copy_supported_codecs_and_transcode_text() {
        let codecs = vec![
            "subrip".to_string(),
            "mov_text".to_string(),
            "hdmv_pgs_subtitle".to_string(),
            "weird_bitmap".to_string(),
        ];
        assert_eq!(
            subtitle_stream_args("mkv", &codecs),
            vec![
                "-map",
                "0:s:0",
                "-c:s:0",
                "copy",
                "-map",
                "0:s:1",
                "-c:s:1",
                "srt",
                "-map",
                "0:s:2",
                "-c:s:2",
                "copy"
            ]
        );
    }

    #[test]
    fn webm_subtitles_convert_text_to_webvtt_and_skip_bitmaps() {
        let codecs = vec!["ass".to_string(), "dvd_subtitle".to_string()];
        assert_eq!(
            subtitle_stream_args("webm", &codecs),
            vec!["-map", "0:s:0", "-c:s", "webvtt"]
        );
        assert!(subtitle_stream_args("avi", &codecs).is_empty());
    }
}
