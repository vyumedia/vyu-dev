// PDF annotations — apply markup strokes as native PDF annotation objects
use std::path::PathBuf;

use lopdf::{dictionary, Dictionary, Document, Object, ObjectId};

use crate::types::{ApplyMarkupRequest, MarkupStrokeData};

#[derive(Clone, Copy)]
struct PageGeometry {
    x0: f64,
    y0: f64,
    width: f64,
    height: f64,
    rotation: i32,
    /// Size of one CSS pixel in PDF user-space points.
    css_to_pt: f64,
}

fn object_number(object: &Object) -> Option<f64> {
    match object {
        Object::Integer(value) => Some(*value as f64),
        Object::Real(value) => Some(*value as f64),
        _ => None,
    }
}

fn inherited_page_entry(doc: &Document, page_id: ObjectId, key: &[u8]) -> Option<Object> {
    let mut current = page_id;
    for _ in 0..32 {
        let dict = doc.get_dictionary(current).ok()?;
        if let Ok(value) = dict.get(key) {
            return Some(value.clone());
        }
        match dict.get(b"Parent") {
            Ok(Object::Reference(parent)) => current = *parent,
            _ => return None,
        }
    }
    None
}

fn page_box(doc: &Document, object: &Object) -> Option<[f64; 4]> {
    let object = match object {
        Object::Reference(id) => doc.get_object(*id).ok()?,
        other => other,
    };
    let Object::Array(values) = object else {
        return None;
    };
    if values.len() < 4 {
        return None;
    }
    Some([
        object_number(&values[0])?,
        object_number(&values[1])?,
        object_number(&values[2])?,
        object_number(&values[3])?,
    ])
}

fn page_geometry(
    doc: &Document,
    page_id: ObjectId,
    fallback_width: f64,
    fallback_height: f64,
    view_rotation: i32,
) -> PageGeometry {
    let rotation = inherited_page_entry(doc, page_id, b"Rotate")
        .and_then(|value| match value {
            Object::Integer(value) => Some(value as i32),
            Object::Real(value) => Some(value.round() as i32),
            _ => None,
        })
        .unwrap_or(0);
    // Strokes are normalized to the page as displayed: its own /Rotate plus
    // the rotation applied in the viewer.
    let rotation = (rotation % 360 + view_rotation % 360).rem_euclid(360);

    let box_values = inherited_page_entry(doc, page_id, b"CropBox")
        .and_then(|value| page_box(doc, &value))
        .or_else(|| {
            inherited_page_entry(doc, page_id, b"MediaBox").and_then(|value| page_box(doc, &value))
        });

    let [x0, y0, x1, y1] = box_values.unwrap_or_else(|| {
        if rotation == 90 || rotation == 270 {
            [0.0, 0.0, fallback_height, fallback_width]
        } else {
            [0.0, 0.0, fallback_width, fallback_height]
        }
    });
    let left = x0.min(x1);
    let bottom = y0.min(y1);
    let width = (x1 - x0).abs().max(1.0);
    let height = (y1 - y0).abs().max(1.0);

    let mut geo = PageGeometry {
        x0: left,
        y0: bottom,
        width,
        height,
        rotation,
        css_to_pt: 1.0,
    };
    let (display_width, display_height) = display_size(&geo);
    let css_to_pt = if fallback_width > 0.0 && display_width > 0.0 {
        display_width / fallback_width
    } else if fallback_height > 0.0 && display_height > 0.0 {
        display_height / fallback_height
    } else {
        1.0
    };
    if css_to_pt.is_finite() && css_to_pt > 0.0 {
        geo.css_to_pt = css_to_pt;
    }
    geo
}

/// Convert normalized display coordinates (top-left origin) to PDF user space.
fn norm_to_pdf(geo: PageGeometry, nx: f64, ny: f64) -> (f64, f64) {
    let (ux, uy) = match geo.rotation {
        90 => (ny, nx),
        180 => (1.0 - nx, ny),
        270 => (1.0 - ny, 1.0 - nx),
        _ => (nx, 1.0 - ny),
    };
    (geo.x0 + ux * geo.width, geo.y0 + uy * geo.height)
}

/// Displayed page size in PDF points (rotation applied).
fn display_size(geo: &PageGeometry) -> (f64, f64) {
    if geo.rotation == 90 || geo.rotation == 270 {
        (geo.height, geo.width)
    } else {
        (geo.width, geo.height)
    }
}

/// Convert display-space points (top-left origin) to PDF user space.
fn display_to_pdf(geo: PageGeometry, dx: f64, dy: f64) -> (f64, f64) {
    let (display_width, display_height) = display_size(&geo);
    let nx = if display_width > 0.0 {
        dx / display_width
    } else {
        0.0
    };
    let ny = if display_height > 0.0 {
        dy / display_height
    } else {
        0.0
    };
    norm_to_pdf(geo, nx, ny)
}

/// Convert a CSS-pixel length (stroke width, font size, padding) to PDF points.
fn css_len_to_pt(geo: PageGeometry, value: f64) -> f64 {
    let scaled = value * geo.css_to_pt;
    if scaled.is_finite() {
        scaled
    } else {
        value
    }
}

fn rect_from_points(points: &[(f64, f64)], padding: f64) -> Vec<Object> {
    if points.is_empty() {
        return vec![
            Object::Real(0.0),
            Object::Real(0.0),
            Object::Real(0.0),
            Object::Real(0.0),
        ];
    }
    let mut min_x = f64::MAX;
    let mut min_y = f64::MAX;
    let mut max_x = f64::MIN;
    let mut max_y = f64::MIN;
    for &(x, y) in points {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    vec![
        Object::Real((min_x - padding) as f32),
        Object::Real((min_y - padding) as f32),
        Object::Real((max_x + padding) as f32),
        Object::Real((max_y + padding) as f32),
    ]
}

fn display_bbox_to_rect(
    geo: PageGeometry,
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    padding: f64,
) -> Vec<Object> {
    let corners = [
        display_to_pdf(geo, min_x, min_y),
        display_to_pdf(geo, max_x, min_y),
        display_to_pdf(geo, min_x, max_y),
        display_to_pdf(geo, max_x, max_y),
    ];
    rect_from_points(&corners, padding)
}

fn border_style(geo: PageGeometry, thickness: f64) -> Vec<Object> {
    let width = css_len_to_pt(geo, thickness).max(0.1);
    vec![
        Object::Integer(0),
        Object::Integer(0),
        Object::Real(width as f32),
    ]
}

fn opacity_value(opacity: f64) -> Object {
    Object::Real(opacity.clamp(0.0, 1.0) as f32)
}

fn rotate_offset(dx: f64, dy: f64, rotation: f64) -> (f64, f64) {
    let cos = rotation.cos();
    let sin = rotation.sin();
    (dx * cos - dy * sin, dx * sin + dy * cos)
}

fn points_to_vertices(points: &[(f64, f64)]) -> Vec<Object> {
    let mut vertices = Vec::with_capacity(points.len() * 2);
    for &(x, y) in points {
        vertices.push(Object::Real(x as f32));
        vertices.push(Object::Real(y as f32));
    }
    vertices
}

#[tauri::command]
pub async fn apply_markup_to_pdf(request: ApplyMarkupRequest) -> Result<(), String> {
    let req = request;
    let path = req.file_path.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let source = PathBuf::from(&path);
        if !source.exists() {
            return Err("Source file does not exist".into());
        }

        // Backup original before modifying
        crate::util::backup_original(&source)?;

        // Open the PDF with lopdf
        let mut doc = Document::load(&source).map_err(|e| format!("Failed to open PDF: {e}"))?;

        let pages = doc.get_pages();

        let mut total_annotations = 0usize;

        for page_data in &req.pages {
            if page_data.strokes.is_empty() {
                continue;
            }

            let page_num = page_data.page_num;
            // Width/height are the page's CSS display size, used to scale
            // stroke and text lengths into PDF user-space points.
            let pw = page_data.width;
            let ph = page_data.height;

            let page_id = match pages.get(&page_num) {
                Some(id) => *id,
                None => {
                    eprintln!("Page {page_num} not found in document, skipping");
                    continue;
                }
            };
            let geo = page_geometry(&doc, page_id, pw, ph, req.view_rotation);

            let mut annot_ids = Vec::new();

            for stroke in &page_data.strokes {
                match stroke_to_annot(stroke, geo) {
                    Ok(mut annot_dict) => {
                        annot_dict.set("P", Object::Reference(page_id));
                        let annot_id = doc.add_object(annot_dict);
                        annot_ids.push(annot_id);
                    }
                    Err(e) => {
                        eprintln!("Skipping stroke: {e}");
                    }
                }
            }

            if annot_ids.is_empty() {
                continue;
            }

            // Read existing /Annots refs
            let mut existing_refs: Vec<Object> = Vec::new();
            if let Ok(page_dict) = doc.get_dictionary(page_id) {
                if let Ok(annots_obj) = page_dict.get(b"Annots") {
                    match annots_obj {
                        Object::Array(arr) => {
                            existing_refs = arr.clone();
                        }
                        Object::Reference(ref_id) => {
                            if let Ok(obj) = doc.get_object(*ref_id) {
                                if let Object::Array(arr) = obj {
                                    existing_refs = arr.clone();
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }

            existing_refs.reserve(annot_ids.len());
            for id in &annot_ids {
                existing_refs.push(Object::Reference(*id));
            }

            // Write Annots back as a direct array (not a reference)
            let page = doc
                .get_dictionary_mut(page_id)
                .map_err(|e| format!("Failed to get page {page_num}: {e}"))?;
            page.set("Annots", existing_refs);

            total_annotations += annot_ids.len();
        }

        eprintln!(
            "Applied {total_annotations} annotations to {} pages",
            req.pages.len()
        );

        // Save to temp file then rename for atomicity
        static PDF_TEMP_NONCE: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(0);
        let nonce = PDF_TEMP_NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let temp_name = format!(
            "{}.pdf_tmp_{}_{}",
            source
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("output"),
            std::process::id(),
            nonce
        );
        let temp_path = source.with_file_name(temp_name);
        if let Err(e) = doc.save(&temp_path) {
            let _ = std::fs::remove_file(&temp_path);
            return Err(format!("Failed to save PDF: {e}"));
        }
        if let Err(e) = crate::util::replace_with_temp(&temp_path, &source) {
            let _ = std::fs::remove_file(&temp_path);
            return Err(e);
        }

        Ok(())
    })
    .await
    .map_err(|e| format!("Thread join error: {e}"))?
}

fn stroke_to_annot(stroke: &MarkupStrokeData, geo: PageGeometry) -> Result<Dictionary, String> {
    match stroke {
        MarkupStrokeData::Freehand(s) => freehand_to_ink(s, geo),
        MarkupStrokeData::Highlight(s) => highlight_to_annot(s, geo),
        MarkupStrokeData::Shape(s) => shape_to_annot(s, geo),
        MarkupStrokeData::Line(s) => line_to_annot(s, geo),
        MarkupStrokeData::Text(s) => text_to_freetext(s, geo),
    }
}

// ── Coordinate helpers ──

/// Parse hex color "#rrggbb" to [r, g, b] in 0..1 range
fn parse_hex_color(hex: &str) -> Result<[f64; 3], String> {
    let hex = hex.trim_start_matches('#');
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("Invalid hex color: {hex}"));
    }
    let r = u8::from_str_radix(&hex[0..2], 16).map_err(|_| "Invalid hex")?;
    let g = u8::from_str_radix(&hex[2..4], 16).map_err(|_| "Invalid hex")?;
    let b = u8::from_str_radix(&hex[4..6], 16).map_err(|_| "Invalid hex")?;
    Ok([r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0])
}

fn color_obj(hex: &str) -> Result<Vec<Object>, String> {
    let [r, g, b] = parse_hex_color(hex)?;
    Ok(vec![
        Object::Real(r as f32),
        Object::Real(g as f32),
        Object::Real(b as f32),
    ])
}

/// Map frontend font name to a standard PDF base font
fn map_font(family: &str) -> &str {
    match family {
        "Arial" | "Segoe UI" | "Verdana" | "Bricolage Grotesque" | "Onest" => {
            "Helvetica"
        }
        "Times New Roman" | "Georgia" => "Times-Roman",
        "Courier New" => "Courier",
        _ => "Helvetica",
    }
}

// ── Freehand → Ink annotation ──

fn freehand_to_ink(
    s: &crate::types::FreehandStrokeData,
    geo: PageGeometry,
) -> Result<Dictionary, String> {
    if s.points.is_empty() {
        return Err("Freehand stroke has no points".into());
    }

    let color = color_obj(&s.color)?;
    let stroke_width = css_len_to_pt(geo, s.thickness).max(0.1);

    let points: Vec<(f64, f64)> = s
        .points
        .iter()
        .map(|p| norm_to_pdf(geo, p.x, p.y))
        .collect();
    let rect = rect_from_points(&points, stroke_width / 2.0);

    // InkList: alternating x,y pairs in PDF coords
    let ink_coords = points_to_vertices(&points);

    Ok(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Ink",
        "Rect" => rect,
        "InkList" => vec![Object::Array(ink_coords)],
        "C" => color,
        "Border" => border_style(geo, s.thickness),
        "CA" => opacity_value(s.opacity),
    })
}

// ── Highlight → Highlight annotation ──

fn display_quad(geo: PageGeometry, ax: f64, ay: f64, bx: f64, by: f64, half_width: f64) -> [(f64, f64); 4] {
    let (display_width, display_height) = display_size(&geo);
    let ax = ax * display_width;
    let ay = ay * display_height;
    let bx = bx * display_width;
    let by = by * display_height;
    let dx = bx - ax;
    let dy = by - ay;
    let length = dx.hypot(dy);
    if length > 1e-9 {
        let px = -dy / length * half_width;
        let py = dx / length * half_width;
        [
            (ax + px, ay + py),
            (bx + px, by + py),
            (bx - px, by - py),
            (ax - px, ay - py),
        ]
    } else {
        [
            (ax - half_width, ay - half_width),
            (ax + half_width, ay - half_width),
            (ax + half_width, ay + half_width),
            (ax - half_width, ay + half_width),
        ]
    }
}

fn quad_to_pdf_points(geo: PageGeometry, quad: [(f64, f64); 4]) -> [(f64, f64); 4] {
    [
        display_to_pdf(geo, quad[0].0, quad[0].1),
        display_to_pdf(geo, quad[1].0, quad[1].1),
        display_to_pdf(geo, quad[2].0, quad[2].1),
        display_to_pdf(geo, quad[3].0, quad[3].1),
    ]
}

/// Flatten a display-ordered quad into PDF QuadPoints order.
fn quad_to_objects(quad: &[(f64, f64); 4]) -> Vec<Object> {
    let mut values = Vec::with_capacity(8);
    // PDF viewers trace p1 -> p2 -> p4 -> p3; our corners are cyclic.
    for index in [0usize, 1, 3, 2] {
        let (x, y) = quad[index];
        values.push(Object::Real(x as f32));
        values.push(Object::Real(y as f32));
    }
    values
}

fn highlight_to_annot(
    s: &crate::types::HighlightStrokeData,
    geo: PageGeometry,
) -> Result<Dictionary, String> {
    let color = color_obj(&s.color)?;
    let half_width = css_len_to_pt(geo, s.thickness).max(0.1) / 2.0;

    let mut quads: Vec<[(f64, f64); 4]> = Vec::new();
    if s.mode == "straight" {
        let x1 = s.x1.unwrap_or(0.0);
        let y1 = s.y1.unwrap_or(0.0);
        let x2 = s.x2.unwrap_or(0.0);
        let y2 = s.y2.unwrap_or(0.0);
        quads.push(quad_to_pdf_points(
            geo,
            display_quad(geo, x1, y1, x2, y2, half_width),
        ));
    } else {
        if s.points.is_empty() {
            return Err("Free highlight has no points".into());
        }
        for pair in s.points.windows(2) {
            quads.push(quad_to_pdf_points(
                geo,
                display_quad(
                    geo,
                    pair[0].x,
                    pair[0].y,
                    pair[1].x,
                    pair[1].y,
                    half_width,
                ),
            ));
        }
        if quads.is_empty() {
            let point = &s.points[0];
            quads.push(quad_to_pdf_points(
                geo,
                display_quad(geo, point.x, point.y, point.x, point.y, half_width),
            ));
        }
    }

    let mut corners = Vec::with_capacity(quads.len() * 4);
    let mut quad_values = Vec::with_capacity(quads.len() * 8);
    for quad in &quads {
        corners.extend_from_slice(quad);
        quad_values.extend(quad_to_objects(quad));
    }
    let rect = rect_from_points(&corners, 0.0);

    Ok(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Highlight",
        "Rect" => rect,
        "QuadPoints" => quad_values,
        "C" => color,
        "CA" => opacity_value(s.opacity),
    })
}

// ── Shape → Square / Circle / Polygon annotation ──

fn shape_to_annot(
    s: &crate::types::ShapeStrokeData,
    geo: PageGeometry,
) -> Result<Dictionary, String> {
    let color = color_obj(&s.color)?;
    let (display_width, display_height) = display_size(&geo);
    let cx = s.cx * display_width;
    let cy = s.cy * display_height;
    let half_w = s.width.abs() * display_width / 2.0;
    let half_h = s.height.abs() * display_height / 2.0;
    let stroke_width = css_len_to_pt(geo, s.thickness).max(0.1);
    let opacity = opacity_value(s.opacity);
    let border = border_style(geo, s.thickness);

    let quarter_turns = (s.rotation / std::f64::consts::FRAC_PI_2).round();
    let axis_aligned =
        (s.rotation - quarter_turns * std::f64::consts::FRAC_PI_2).abs() < 1e-4;
    let swapped = axis_aligned && (quarter_turns as i64).rem_euclid(2) == 1;
    let (axis_half_w, axis_half_h) = if swapped {
        (half_h, half_w)
    } else {
        (half_w, half_h)
    };

    let axis_rect = || {
        display_bbox_to_rect(
            geo,
            cx - axis_half_w,
            cy - axis_half_h,
            cx + axis_half_w,
            cy + axis_half_h,
            stroke_width / 2.0,
        )
    };
    let rotated_points = |local_points: &[(f64, f64)]| -> Vec<(f64, f64)> {
        local_points
            .iter()
            .map(|&(dx, dy)| {
                let (rx, ry) = rotate_offset(dx, dy, s.rotation);
                display_to_pdf(geo, cx + rx, cy + ry)
            })
            .collect()
    };
    let polygon_dict = |points: &[(f64, f64)]| {
        let mut dict = dictionary! {
            "Type" => "Annot",
            "Subtype" => "Polygon",
            "Rect" => rect_from_points(points, stroke_width / 2.0),
            "Vertices" => points_to_vertices(points),
            "C" => color.clone(),
            "Border" => border.clone(),
            "CA" => opacity.clone(),
            "IT" => "Polygon",
        };
        if s.fill {
            if let Ok(ic) = color_obj(&s.color) {
                dict.set("IC", ic);
            }
        }
        dict
    };

    let make_axis_dict = |subtype: &str| -> Result<Dictionary, String> {
        let mut dict = dictionary! {
            "Type" => "Annot",
            "Subtype" => subtype,
            "Rect" => axis_rect(),
            "C" => color.clone(),
            "Border" => border.clone(),
            "CA" => opacity.clone(),
        };
        if s.fill {
            dict.set("IC", color_obj(&s.color)?);
        }
        Ok(dict)
    };

    match s.shape.as_str() {
        "square" if axis_aligned => make_axis_dict("Square"),
        "square" => {
            let corners = rotated_points(&[
                (-half_w, -half_h),
                (half_w, -half_h),
                (half_w, half_h),
                (-half_w, half_h),
            ]);
            Ok(polygon_dict(&corners))
        }
        "circle" if axis_aligned => make_axis_dict("Circle"),
        "circle" => {
            let segments = 64;
            let mut local = Vec::with_capacity(segments);
            for index in 0..segments {
                let angle = index as f64 * std::f64::consts::TAU / segments as f64;
                local.push((half_w * angle.cos(), half_h * angle.sin()));
            }
            let points = rotated_points(&local);
            Ok(polygon_dict(&points))
        }
        "triangle" => {
            let points = rotated_points(&[
                (0.0, -half_h),
                (half_w, half_h),
                (-half_w, half_h),
            ]);
            Ok(polygon_dict(&points))
        }
        _ => Err(format!("Unknown shape: {}", s.shape)),
    }
}

// ── Line → Line / PolyLine annotation ──

fn line_to_annot(
    s: &crate::types::LineStrokeData,
    geo: PageGeometry,
) -> Result<Dictionary, String> {
    let color = color_obj(&s.color)?;
    let border = border_style(geo, s.thickness);
    let opacity = opacity_value(s.opacity);
    let stroke_width = css_len_to_pt(geo, s.thickness).max(0.1);
    let has_arrow =
        s.line_type == "arrow" || s.line_type == "bidirectional-arrow";
    let arrow_padding = if has_arrow {
        css_len_to_pt(geo, (s.thickness * 4.0).max(10.0))
    } else {
        0.0
    };
    let rect_padding = stroke_width / 2.0 + arrow_padding;

    let mut dict = if s.is_path && s.points.len() >= 2 {
        let points: Vec<(f64, f64)> = s
            .points
            .iter()
            .map(|point| norm_to_pdf(geo, point.x, point.y))
            .collect();
        dictionary! {
            "Type" => "Annot",
            "Subtype" => "PolyLine",
            "Rect" => rect_from_points(&points, rect_padding),
            "Vertices" => points_to_vertices(&points),
            "C" => color,
            "Border" => border,
            "CA" => opacity,
        }
    } else {
        let (x1_pdf, y1_pdf) = norm_to_pdf(geo, s.x1, s.y1);
        let (x2_pdf, y2_pdf) = norm_to_pdf(geo, s.x2, s.y2);
        let points = [(x1_pdf, y1_pdf), (x2_pdf, y2_pdf)];
        dictionary! {
            "Type" => "Annot",
            "Subtype" => "Line",
            "Rect" => rect_from_points(&points, rect_padding),
            "L" => points_to_vertices(&points),
            "C" => color,
            "Border" => border,
            "CA" => opacity,
        }
    };

    let line_ends = match s.line_type.as_str() {
        "arrow" => Some((b"None".to_vec(), b"OpenArrow".to_vec())),
        "bidirectional-arrow" => {
            Some((b"OpenArrow".to_vec(), b"OpenArrow".to_vec()))
        }
        _ => None,
    };
    if let Some((start, end)) = line_ends {
        dict.set(
            "LE",
            vec![Object::Name(start), Object::Name(end)],
        );
    }

    Ok(dict)
}

// ── Text → FreeText annotation ──

fn pdf_font_name(family: &str, bold: bool, italic: bool) -> &'static str {
    match (map_font(family), bold, italic) {
        ("Times-Roman", true, true) => "Times-BoldItalic",
        ("Times-Roman", true, false) => "Times-Bold",
        ("Times-Roman", false, true) => "Times-Italic",
        ("Times-Roman", false, false) => "Times-Roman",
        ("Courier", true, true) => "Courier-BoldOblique",
        ("Courier", true, false) => "Courier-Bold",
        ("Courier", false, true) => "Courier-Oblique",
        ("Courier", false, false) => "Courier",
        (_, true, true) => "Helvetica-BoldOblique",
        (_, true, false) => "Helvetica-Bold",
        (_, false, true) => "Helvetica-Oblique",
        (_, false, false) => "Helvetica",
    }
}

fn text_to_freetext(
    s: &crate::types::TextStrokeData,
    geo: PageGeometry,
) -> Result<Dictionary, String> {
    let [r, g, b] = parse_hex_color(&s.color)?;
    let color = vec![
        Object::Real(r as f32),
        Object::Real(g as f32),
        Object::Real(b as f32),
    ];

    let (display_width, display_height) = display_size(&geo);
    let font_size = css_len_to_pt(geo, s.font_size).max(0.1);
    let padding = css_len_to_pt(geo, 6.0 * (s.font_size / 16.0));
    let extra_width = css_len_to_pt(geo, s.box_extra_width);
    // Match DrawOverlay's text box estimate, now entirely in PDF points.
    let text_width = s.text.chars().count() as f64 * font_size * 0.55;
    let box_width = text_width + padding * 2.0 + extra_width;
    let box_height = font_size * 1.2 + padding;

    let center_x = s.x * display_width;
    let center_y = s.y * display_height;
    let half_w = box_width / 2.0;
    let half_h = box_height / 2.0;
    let corners: Vec<(f64, f64)> = [
        (-half_w, -half_h),
        (half_w, -half_h),
        (half_w, half_h),
        (-half_w, half_h),
    ]
    .iter()
    .map(|&(dx, dy)| {
        let (rx, ry) = rotate_offset(dx, dy, s.rotation);
        display_to_pdf(geo, center_x + rx, center_y + ry)
    })
    .collect();
    let rect = rect_from_points(&corners, 0.0);

    let font_name = pdf_font_name(&s.font_family, s.bold, s.italic);
    let da = format!(
        "/{font_name} {fs} Tf {r:.3} {g:.3} {b:.3} rg",
        fs = font_size,
    );

    let mut dict = dictionary! {
        "Type" => "Annot",
        "Subtype" => "FreeText",
        "Rect" => rect,
        "Contents" => Object::string_literal(s.text.as_str()),
        "C" => color,
        "DA" => Object::string_literal(da.as_str()),
        "Q" => Object::Integer(match s.align.as_str() {
            "center" => 1,
            "right" => 2,
            _ => 0,
        }),
    };

    let rotation_deg = (-s.rotation.to_degrees()).round() as i32;
    let rotation_deg = rotation_deg.rem_euclid(360);
    if rotation_deg != 0 {
        dict.set("Rotate", Object::Integer(rotation_deg as i64));
    }

    if s.underline || s.strikethrough {
        let mut decorations = Vec::new();
        if s.underline {
            decorations.push("underline");
        }
        if s.strikethrough {
            decorations.push("line-through");
        }
        let ds = format!(
            "font-family: {}; font-size: {}pt; text-decoration: {};",
            s.font_family,
            font_size,
            decorations.join(" ")
        );
        dict.set("DS", Object::string_literal(ds.as_str()));
    }

    if s.bg_enabled {
        if let Ok(bg) = color_obj(&s.bg_color) {
            dict.set("IC", bg);
        }
    }

    Ok(dict)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::*;

    fn geo(rotation: i32) -> PageGeometry {
        PageGeometry {
            x0: 10.0,
            y0: 20.0,
            width: 100.0,
            height: 200.0,
            rotation,
            css_to_pt: 1.0,
        }
    }

    fn geo_with_css_scale(rotation: i32, css_to_pt: f64) -> PageGeometry {
        PageGeometry {
            css_to_pt,
            ..geo(rotation)
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.001
    }

    fn get_real(dict: &Dictionary, key: &[u8]) -> f64 {
        match dict.get(key).unwrap() {
            Object::Real(value) => *value as f64,
            Object::Integer(value) => *value as f64,
            other => panic!("expected number for {key:?}, got {other:?}"),
        }
    }

    fn get_int(dict: &Dictionary, key: &[u8]) -> i64 {
        match dict.get(key).unwrap() {
            Object::Integer(value) => *value,
            other => panic!("expected integer for {key:?}, got {other:?}"),
        }
    }

    fn get_name(dict: &Dictionary, key: &[u8]) -> String {
        match dict.get(key).unwrap() {
            Object::Name(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            other => panic!("expected name for {key:?}, got {other:?}"),
        }
    }

    fn get_string(dict: &Dictionary, key: &[u8]) -> String {
        match dict.get(key).unwrap() {
            Object::String(bytes, _) => String::from_utf8_lossy(bytes).into_owned(),
            other => panic!("expected string for {key:?}, got {other:?}"),
        }
    }

    fn get_array<'a>(dict: &'a Dictionary, key: &[u8]) -> &'a Vec<Object> {
        match dict.get(key).unwrap() {
            Object::Array(values) => values,
            other => panic!("expected array for {key:?}, got {other:?}"),
        }
    }

    #[test]
    fn geometry_adds_viewer_rotation_to_page_rotation() {
        let mut doc = Document::with_version("1.5");
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Rotate" => Object::Integer(270),
            "MediaBox" => vec![Object::Integer(0), Object::Integer(0), Object::Integer(100), Object::Integer(200)],
        });
        assert_eq!(page_geometry(&doc, page_id, 0.0, 0.0, 0).rotation, 270);
        assert_eq!(page_geometry(&doc, page_id, 0.0, 0.0, 90).rotation, 0);
        assert_eq!(page_geometry(&doc, page_id, 0.0, 0.0, 180).rotation, 90);
    }

    #[test]
    fn rejects_multibyte_color_codes_without_panicking() {
        assert!(parse_hex_color("#ééé").is_err());
        assert!(parse_hex_color("#ff00").is_err());
        assert!(parse_hex_color("#ff0000").is_ok());
    }

    #[test]
    fn maps_pdf_base14_font_variants() {
        assert_eq!(pdf_font_name("Times New Roman", false, false), "Times-Roman");
        assert_eq!(pdf_font_name("Times New Roman", true, false), "Times-Bold");
        assert_eq!(pdf_font_name("Times New Roman", false, true), "Times-Italic");
        assert_eq!(pdf_font_name("Times New Roman", true, true), "Times-BoldItalic");
        assert_eq!(pdf_font_name("Arial", false, false), "Helvetica");
        assert_eq!(pdf_font_name("Arial", true, true), "Helvetica-BoldOblique");
        assert_eq!(pdf_font_name("Courier New", false, true), "Courier-Oblique");
        assert_eq!(pdf_font_name("Courier New", true, true), "Courier-BoldOblique");
    }

    #[test]
    fn maps_display_corners_for_each_rotation() {
        let g0 = geo(0);
        assert!(close(norm_to_pdf(g0, 0.0, 0.0).1, 220.0));
        let g90 = geo(90);
        let (x, y) = norm_to_pdf(g90, 0.0, 0.0);
        assert!(close(x, 10.0) && close(y, 20.0));
        let (x, y) = norm_to_pdf(g90, 1.0, 0.0);
        assert!(close(x, 10.0) && close(y, 220.0));
        let g180 = geo(180);
        let (x, y) = norm_to_pdf(g180, 0.0, 0.0);
        assert!(close(x, 110.0) && close(y, 20.0));
        let g270 = geo(270);
        let (x, y) = norm_to_pdf(g270, 0.0, 0.0);
        assert!(close(x, 110.0) && close(y, 220.0));
    }

    #[test]
    fn derives_css_scale_from_page_display_size() {
        let mut doc = Document::with_version("1.5");
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "MediaBox" => vec![Object::Integer(0), Object::Integer(0), Object::Integer(100), Object::Integer(200)],
        });
        let g = page_geometry(&doc, page_id, 200.0, 400.0, 0);
        assert!(close(g.css_to_pt, 0.5));
        assert!(close(css_len_to_pt(g, 4.0), 2.0));
    }

    #[test]
    fn converts_stroke_width_and_preserves_opacity() {
        let g = geo_with_css_scale(0, 0.5);
        let stroke = FreehandStrokeData {
            points: vec![
                DrawPoint { x: 0.1, y: 0.1 },
                DrawPoint { x: 0.5, y: 0.5 },
            ],
            color: "#ff0000".into(),
            thickness: 4.0,
            opacity: 0.4,
        };
        let dict = freehand_to_ink(&stroke, g).unwrap();
        let border = get_array(&dict, b"Border");
        assert!(close(object_number(&border[2]).unwrap(), 2.0));
        assert!(close(get_real(&dict, b"CA"), 0.4));
    }

    #[test]
    fn diagonal_highlight_uses_tight_quad_not_page_bbox() {
        let g = geo(0);
        let stroke = HighlightStrokeData {
            mode: "straight".into(),
            points: vec![],
            x1: Some(0.1),
            y1: Some(0.1),
            x2: Some(0.3),
            y2: Some(0.5),
            color: "#f5c518".into(),
            thickness: 10.0,
            opacity: 0.4,
        };
        let dict = highlight_to_annot(&stroke, g).unwrap();
        let quads = get_array(&dict, b"QuadPoints");
        assert_eq!(quads.len(), 8);
        let rect = get_array(&dict, b"Rect");
        let width = object_number(&rect[2]).unwrap() - object_number(&rect[0]).unwrap();
        let height = object_number(&rect[3]).unwrap() - object_number(&rect[1]).unwrap();
        assert!(width < 40.0, "quad bbox width was {width}");
        assert!(height < 100.0, "quad bbox height was {height}");
    }

    #[test]
    fn free_highlight_emits_one_quad_per_segment() {
        let g = geo(0);
        let stroke = HighlightStrokeData {
            mode: "free".into(),
            points: vec![
                DrawPoint { x: 0.1, y: 0.1 },
                DrawPoint { x: 0.5, y: 0.1 },
                DrawPoint { x: 0.5, y: 0.4 },
            ],
            x1: None,
            y1: None,
            x2: None,
            y2: None,
            color: "#f5c518".into(),
            thickness: 12.0,
            opacity: 0.4,
        };
        let dict = highlight_to_annot(&stroke, g).unwrap();
        let quads = get_array(&dict, b"QuadPoints");
        assert_eq!(quads.len(), 16);
    }

    #[test]
    fn path_lines_use_vertices_and_single_arrow_targets_the_end() {
        let g = geo(0);
        let stroke = LineStrokeData {
            x1: 0.1,
            y1: 0.1,
            x2: 0.9,
            y2: 0.9,
            is_path: true,
            points: vec![
                DrawPoint { x: 0.1, y: 0.1 },
                DrawPoint { x: 0.5, y: 0.3 },
                DrawPoint { x: 0.9, y: 0.4 },
            ],
            line_type: "arrow".into(),
            color: "#3b82f6".into(),
            thickness: 4.0,
            opacity: 0.5,
        };
        let dict = line_to_annot(&stroke, g).unwrap();
        assert_eq!(get_name(&dict, b"Subtype"), "PolyLine");
        assert_eq!(get_array(&dict, b"Vertices").len(), 6);
        assert!(!dict.has(b"L"));
        let border = get_array(&dict, b"Border");
        assert!(close(object_number(&border[2]).unwrap(), 4.0));
        assert!(close(get_real(&dict, b"CA"), 0.5));
        let line_ends = get_array(&dict, b"LE");
        assert_eq!(
            match &line_ends[0] {
                Object::Name(bytes) => String::from_utf8_lossy(bytes).into_owned(),
                _ => panic!("expected LE name"),
            },
            "None"
        );
        assert_eq!(
            match &line_ends[1] {
                Object::Name(bytes) => String::from_utf8_lossy(bytes).into_owned(),
                _ => panic!("expected LE name"),
            },
            "OpenArrow"
        );
    }

    #[test]
    fn bidirectional_arrow_keeps_both_line_ends() {
        let g = geo(0);
        let stroke = LineStrokeData {
            x1: 0.1,
            y1: 0.2,
            x2: 0.8,
            y2: 0.9,
            is_path: false,
            points: vec![],
            line_type: "bidirectional-arrow".into(),
            color: "#3b82f6".into(),
            thickness: 2.0,
            opacity: 1.0,
        };
        let dict = line_to_annot(&stroke, g).unwrap();
        assert_eq!(get_name(&dict, b"Subtype"), "Line");
        assert_eq!(get_array(&dict, b"L").len(), 4);
        let line_ends = get_array(&dict, b"LE");
        for object in line_ends {
            match object {
                Object::Name(bytes) => {
                    assert_eq!(String::from_utf8_lossy(bytes), "OpenArrow")
                }
                _ => panic!("expected LE name"),
            }
        }
    }

    #[test]
    fn rotated_shape_uses_polygon_with_opacity_and_fill() {
        let g = geo(0);
        let stroke = ShapeStrokeData {
            shape: "square".into(),
            cx: 0.5,
            cy: 0.5,
            width: 0.2,
            height: 0.1,
            rotation: std::f64::consts::FRAC_PI_4,
            fill: true,
            color: "#ec4899".into(),
            thickness: 3.0,
            opacity: 0.25,
        };
        let dict = shape_to_annot(&stroke, g).unwrap();
        assert_eq!(get_name(&dict, b"Subtype"), "Polygon");
        assert_eq!(get_array(&dict, b"Vertices").len(), 8);
        assert!(close(get_real(&dict, b"CA"), 0.25));
        assert!(dict.has(b"IC"));
    }

    #[test]
    fn unrotated_shapes_keep_native_subtypes() {
        let g = geo(0);
        let base = ShapeStrokeData {
            shape: "circle".into(),
            cx: 0.5,
            cy: 0.5,
            width: 0.2,
            height: 0.2,
            rotation: 0.0,
            fill: false,
            color: "#4ade80".into(),
            thickness: 3.0,
            opacity: 1.0,
        };
        let circle = shape_to_annot(&base, g).unwrap();
        assert_eq!(get_name(&circle, b"Subtype"), "Circle");
        assert!(!circle.has(b"IC"));
        let square = shape_to_annot(
            &ShapeStrokeData {
                shape: "square".into(),
                ..base
            },
            g,
        )
        .unwrap();
        assert_eq!(get_name(&square, b"Subtype"), "Square");
    }

    #[test]
    fn freetext_converts_font_size_padding_rotation_and_decoration() {
        let g = geo_with_css_scale(0, 0.5);
        let stroke = TextStrokeData {
            x: 0.5,
            y: 0.5,
            text: "Hello".into(),
            color: "#000000".into(),
            font_family: "Arial".into(),
            font_size: 20.0,
            rotation: std::f64::consts::FRAC_PI_2,
            box_extra_width: 8.0,
            bold: false,
            italic: false,
            underline: true,
            strikethrough: true,
            align: "left".into(),
            bg_color: "#ffffff".into(),
            bg_enabled: false,
        };
        let dict = text_to_freetext(&stroke, g).unwrap();
        let da = get_string(&dict, b"DA");
        assert!(da.contains(" 10 Tf "), "DA was {da}");
        assert_eq!(get_int(&dict, b"Rotate"), 270);
        let ds = get_string(&dict, b"DS");
        assert!(ds.contains("underline"));
        assert!(ds.contains("line-through"));
    }
}
