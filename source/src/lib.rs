//! Générateur de grip — motif antidérapant sur une face plane (y compris disque) ou cylindrique.
wit_bindgen::generate!({ path: "wit", world: "command-dialog-plugin" });

use craft::plugin::commands;
use craft::plugin::types::{FieldFailure, PluginError};
use exports::craft::plugin::dialog_provider::Guest as DialogGuest;
use exports::craft::plugin::entry::Guest as EntryGuest;
use serde_json::{Value, json};

struct Plugin;

impl EntryGuest for Plugin {
    fn execute(entry: String, params: String) -> Result<String, PluginError> {
        match entry.as_str() {
            "grip" => grip(&params),
            _ => Err(invalid("entry", format!("entrée inconnue : {entry}"))),
        }
    }
}

impl DialogGuest for Plugin {
    // Hook kept for the WIT world but unused (`dialog_hook: false`): live patches + preview
    // refusals were resetting the dialog scroll after the first parameter edit.
    fn update_fields(_entry: String, _values: String) -> Result<String, PluginError> {
        Ok("{}".into())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FaceKind {
    Plane,
    Cylinder,
}

struct Settings {
    body: String,
    point: Value,
    index: u64,
    kind: FaceKind,
    mode: String,
    profondeur: f64,
    motif: String,
    lignes: u32,
    colonnes: u32,
    zone: String,
    marge: f64,
    /// Join the motif into the selected body (default). When false and mode is relief,
    /// leave any new bodies separate instead of combining them.
    fusion: bool,
}

fn grip(params: &str) -> Result<String, PluginError> {
    let parsed: Value = serde_json::from_str(params).map_err(|e| invalid("params", e))?;
    let set = settings(&parsed)?;
    if set.zone == "dediee" {
        return Err(invalid(
            "zone",
            "la zone dédiée arrive bientôt — choisis « toute la face »",
        ));
    }

    let face = face_info(&set.body, set.index)?;
    ensure_face_allows_grip(&set.body, &face)?;

    let before_bodies = body_names()?;
    let (sketch_name, count, kind) = match set.kind {
        FaceKind::Plane => grip_plane(&set, &face)?,
        FaceKind::Cylinder => grip_cylinder(&set, &face)?,
    };
    let joined = if set.fusion {
        join_new_bodies_to(&set.body, &before_bodies)?
    } else {
        0
    };

    Ok(json!({
        "esquisse": sketch_name,
        "feature": "Grip",
        "face_kind": kind,
        "motif": set.motif,
        "mode": set.mode,
        "profondeur_mm": set.profondeur,
        "elements": count,
        "lignes": set.lignes,
        "colonnes": set.colonnes,
        "fusion": set.fusion,
        "corps_fusionnes": joined
    })
    .to_string())
}

fn grip_plane(set: &Settings, _face: &Value) -> Result<(String, u32, &'static str), PluginError> {
    let hidden = hide_other_bodies(&set.body)?;
    let result = (|| {
        let sketch_name = fresh_sketch("Grip")?;
        let created = run(
            "sketch.create",
            json!({
                "name": sketch_name,
                "project_edges": true,
                "plane": {"face": set.point, "body": set.body, "index": set.index}
            }),
        )?;
        let sketch_id = created
            .get("id")
            .cloned()
            .or_else(|| created.get("sketch").cloned())
            .ok_or_else(|| invalid("esquisse", "l'esquisse n'a pas d'identifiant"))?;
        let sketch_name = created
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(&sketch_name)
            .to_string();

        let outline = run("sketch.inspect", json!({"sketch": sketch_id}))?;
        let projected = curve_ids(&outline);
        let (minx, miny, maxx, maxy) = bounds_of(&outline)?;
        if maxx - minx < set.marge * 2.0 + 1.0 || maxy - miny < set.marge * 2.0 + 1.0 {
            return Err(invalid("face", "la face est trop petite pour ce motif"));
        }
        let clip = disk_clip_of(&outline, set.marge);
        let count = draw_pattern(&sketch_id, set, minx, miny, maxx, maxy, clip.as_ref())?;
        if count == 0 {
            return Err(invalid("motif", "aucun élément n'a pu être placé sur cette face"));
        }
        if !projected.is_empty() {
            let _ = run(
                "sketch.delete",
                json!({"sketch": sketch_id, "entities": projected}),
            );
        }
        run("sketch.finish", json!({}))?;
        let _ = emboss_on(&sketch_id, set, &set.point)?;
        Ok((sketch_name, count, "plane"))
    })();
    show_bodies(&hidden);
    result
}

fn grip_cylinder(set: &Settings, face: &Value) -> Result<(String, u32, &'static str), PluginError> {
    let cyl = face
        .get("cylinder")
        .ok_or_else(|| invalid("face", "données cylindre manquantes"))?;
    let radius = cyl
        .get("radius")
        .and_then(|v| v.as_f64())
        .ok_or_else(|| invalid("face", "rayon cylindre manquant"))?;
    let axis = vec3(cyl.get("axis")).ok_or_else(|| invalid("face", "axe cylindre manquant"))?;
    let c0 = vec3(cyl.get("origin")).ok_or_else(|| invalid("face", "origine cylindre manquante"))?;
    let pick = vec3(Some(&set.point)).ok_or_else(|| invalid("face", "point de face invalide"))?;
    let axis_u = unit(axis);
    let to_pick = sub(pick, c0);
    let axial_pick = dot(to_pick, axis_u);
    let mut radial = sub(to_pick, scale(axis_u, axial_pick));
    if len(radial) < 1e-6 {
        radial = if axis_u[2].abs() < 0.9 {
            unit(cross(axis_u, [0.0, 0.0, 1.0]))
        } else {
            unit(cross(axis_u, [1.0, 0.0, 0.0]))
        };
    } else {
        radial = unit(radial);
    }

    let axial = face
        .get("centroid")
        .and_then(vec3_val)
        .map(|c| dot(sub(c, c0), axis_u))
        .unwrap_or(axial_pick);

    let area = face.get("area").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let height = if area > 1.0 {
        (area / (2.0 * std::f64::consts::PI * radius)).clamp(2.0, 500.0)
    } else {
        20.0
    };
    let half_h = (height / 2.0 * 0.72 - set.marge).max(1.2);
    // Equal angular spacing: one emboss per column, rotated by 360°/colonnes.
    // (solid.pattern.circular cannot copy emboss yet.)
    let around = set.colonnes.max(1);
    let pitch = (2.0 * std::f64::consts::PI * radius) / around as f64;
    let half_w = (pitch * 0.42).clamp(0.8, 12.0);
    let y_dir = axis_u;
    let step = std::f64::consts::TAU / around as f64;

    // Hide every other body so emboss cannot bleed onto the lid / neighbours.
    let hidden = hide_other_bodies(&set.body)?;

    let result = (|| {
        let mut last_err = None;
        let mut total = 0u32;
        let mut first_sketch = String::new();
        // +1 / -1 for tangent x relative to radial; resolved on the first sector.
        let mut wind_sign: Option<f64> = None;

        for col in 0..around {
            let radial_i = rotate_around(radial, axis_u, col as f64 * step);
            let plane_origin = add(add(c0, scale(axis_u, axial)), scale(radial_i, radius));
            let face_point = json!([plane_origin[0], plane_origin[1], plane_origin[2]]);
            let x_base = unit(cross(axis_u, radial_i));
            let signs: Vec<f64> = match wind_sign {
                Some(s) => vec![s],
                None => vec![1.0, -1.0],
            };

            let mut placed = false;
            for sign in signs {
                let wind = scale(x_base, sign);
                let sketch_name = fresh_sketch("Grip")?;
                let created = match run(
                    "sketch.create",
                    json!({
                        "name": sketch_name,
                        "plane": {
                            "origin": plane_origin,
                            "x_dir": wind,
                            "y_dir": y_dir
                        }
                    }),
                ) {
                    Ok(v) => v,
                    Err(e) => {
                        last_err = Some(e);
                        continue;
                    }
                };
                let sketch_id = match created
                    .get("id")
                    .cloned()
                    .or_else(|| created.get("sketch").cloned())
                {
                    Some(id) => id,
                    None => {
                        last_err = Some(invalid("esquisse", "l'esquisse n'a pas d'identifiant"));
                        continue;
                    }
                };
                let sketch_name = created
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&sketch_name)
                    .to_string();

                let count = match draw_cylinder_sector(&sketch_id, set, half_w, half_h) {
                    Ok(c) if c > 0 => c,
                    Ok(_) => {
                        last_err = Some(invalid("motif", "aucun élément n'a pu être placé"));
                        let _ = run("sketch.finish", json!({}));
                        continue;
                    }
                    Err(e) => {
                        last_err = Some(e);
                        let _ = run("sketch.finish", json!({}));
                        continue;
                    }
                };
                run("sketch.finish", json!({}))?;
                match emboss_on(&sketch_id, set, &face_point) {
                    Ok(_) => {
                        wind_sign = Some(sign);
                        total += count;
                        if first_sketch.is_empty() {
                            first_sketch = sketch_name;
                        }
                        placed = true;
                        break;
                    }
                    Err(e) => {
                        last_err = Some(e);
                    }
                }
            }
            if !placed {
                return Err(last_err.unwrap_or_else(|| {
                    invalid(
                        "face",
                        "le grip cylindre n'a pas pu s'appliquer — réessaie sur la paroi lisse",
                    )
                }));
            }
        }
        Ok((first_sketch, total, "cylinder"))
    })();

    show_bodies(&hidden);
    result
}

/// One vertical strip of the pattern (one angular column on the cylinder).
fn draw_cylinder_sector(
    sketch: &Value,
    set: &Settings,
    half_w: f64,
    half_h: f64,
) -> Result<u32, PluginError> {
    let rows = set.lignes.max(1);
    match set.motif.as_str() {
        "carres" | "ronds" => {
            let cell_h = (2.0 * half_h) / rows as f64;
            let size = half_w.min(cell_h * 0.55).max(0.35);
            let half = size / 2.0;
            let mut count = 0u32;
            for row in 0..rows {
                let cy = -half_h + (row as f64 + 0.5) * cell_h;
                if set.motif == "carres" {
                    run(
                        "sketch.rectangle.two_point",
                        json!({
                            "sketch": sketch,
                            "p0": [-half, cy - half],
                            "p1": [half, cy + half],
                            "connect": false
                        }),
                    )?;
                } else {
                    run(
                        "sketch.circle.center",
                        json!({
                            "sketch": sketch,
                            "center": [0.0, cy],
                            "radius": half,
                            "connect": false
                        }),
                    )?;
                }
                count += 1;
            }
            Ok(count)
        }
        "traits_v" => {
            let thickness = (half_w * 0.7).clamp(0.25, 1.5);
            let half = thickness / 2.0;
            run(
                "sketch.rectangle.two_point",
                json!({
                    "sketch": sketch,
                    "p0": [-half, -half_h],
                    "p1": [half, half_h],
                    "connect": false
                }),
            )?;
            Ok(1)
        }
        "traits_h" => {
            let pitch = (2.0 * half_h) / rows as f64;
            let thickness = (pitch * 0.35).clamp(0.25, 1.5);
            let half = thickness / 2.0;
            let mut count = 0u32;
            for row in 0..rows {
                let cy = -half_h + (row as f64 + 0.5) * pitch;
                run(
                    "sketch.rectangle.two_point",
                    json!({
                        "sketch": sketch,
                        "p0": [-half_w, cy - half],
                        "p1": [half_w, cy + half],
                        "connect": false
                    }),
                )?;
                count += 1;
            }
            Ok(count)
        }
        _ => Err(invalid("motif", "motif inconnu")),
    }
}

fn emboss_on(sketch: &Value, set: &Settings, face_point: &Value) -> Result<String, PluginError> {
    let emboss_mode = if set.mode == "relief" { "emboss" } else { "deboss" };
    let feature_name = fresh_feature("Grip")?;
    // Creux always cuts the selected body. Relief without fusion may spawn a new body.
    let mut args = json!({
        "sketch": sketch,
        "depth": set.profondeur,
        "mode": emboss_mode,
        "face": face_point,
        "participants": [set.body],
        "name": feature_name
    });
    if set.fusion || set.mode == "creux" {
        args["targets"] = json!([set.body]);
    } else {
        args["body_name"] = json!(fresh_body_name("Grip corps")?);
    }
    run("solid.emboss", args)?;
    Ok(feature_name)
}

fn fresh_body_name(base: &str) -> Result<String, PluginError> {
    let names = body_names()?;
    if !names.iter().any(|n| n == base) {
        return Ok(base.to_string());
    }
    for index in 2..80 {
        let candidate = format!("{base} {index}");
        if !names.iter().any(|n| n == &candidate) {
            return Ok(candidate);
        }
    }
    Err(invalid("corps", "trop de corps Grip déjà présents"))
}

/// Join bodies created by this run into `keep` (Boolean join, one undo step per tool).
fn join_new_bodies_to(keep: &str, before: &[String]) -> Result<u32, PluginError> {
    let after = body_names()?;
    let newcomers: Vec<String> = after
        .into_iter()
        .filter(|name| name != keep && !before.iter().any(|b| b == name))
        .collect();
    if newcomers.is_empty() {
        return Ok(0);
    }
    run(
        "solid.combine",
        json!({
            "target": keep,
            "tools": newcomers,
            "operation": "join",
            "touching": "one_body",
            "name": "Grip fusion"
        }),
    )?;
    Ok(newcomers.len() as u32)
}

fn body_names() -> Result<Vec<String>, PluginError> {
    let design = run(
        "document.inspect",
        json!({"timeline": false, "bodies": true, "measure": false}),
    )?;
    Ok(design
        .get("bodies")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|b| b.get("name").and_then(|v| v.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default())
}

fn hide_other_bodies(keep: &str) -> Result<Vec<String>, PluginError> {
    let others: Vec<String> = body_names()?
        .into_iter()
        .filter(|name| name != keep)
        .collect();
    if !others.is_empty() {
        run(
            "browser.visibility",
            json!({"visible": false, "items": others}),
        )?;
    }
    Ok(others)
}

fn show_bodies(names: &[String]) {
    if names.is_empty() {
        return;
    }
    let _ = run(
        "browser.visibility",
        json!({"visible": true, "items": names}),
    );
}

fn vec3(value: Option<&Value>) -> Option<[f64; 3]> {
    vec3_val(value?)
}

fn vec3_val(value: &Value) -> Option<[f64; 3]> {
    let arr = value.as_array()?;
    Some([
        arr.first()?.as_f64()?,
        arr.get(1)?.as_f64()?,
        arr.get(2)?.as_f64()?,
    ])
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn len(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: [f64; 3]) -> [f64; 3] {
    let n = len(a);
    if n < 1e-12 {
        [1.0, 0.0, 0.0]
    } else {
        scale(a, 1.0 / n)
    }
}
fn rotate_around(v: [f64; 3], axis: [f64; 3], angle: f64) -> [f64; 3] {
    let c = angle.cos();
    let s = angle.sin();
    let parallel = scale(axis, dot(v, axis));
    let perp = sub(v, parallel);
    add(add(parallel, scale(perp, c)), scale(cross(axis, v), s))
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn settings(parsed: &Value) -> Result<Settings, PluginError> {
    let face = parsed
        .get("face")
        .and_then(|v| v.as_array())
        .and_then(|faces| faces.first())
        .ok_or_else(|| invalid("face", "choisis une face"))?;
    let body = face
        .get("body")
        .and_then(|v| v.as_str())
        .ok_or_else(|| invalid("face", "la face n'a pas de corps"))?
        .to_string();
    let point = face
        .get("point")
        .cloned()
        .ok_or_else(|| invalid("face", "la face n'a pas de point"))?;
    let index = face
        .get("index")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| invalid("face", "la face n'a pas d'index"))?;

    let info = face_info(&body, index)?;
    let kind = face_kind_of(&info)?;

    let mode = parsed
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("creux")
        .to_string();
    if mode != "relief" && mode != "creux" {
        return Err(invalid("mode", "relief ou creux"));
    }
    let profondeur = number_field(parsed, "profondeur", 0.4)?;
    if !(0.05..=3.0).contains(&profondeur) {
        return Err(invalid("profondeur", "entre 0,05 et 3 mm"));
    }
    let motif = parsed
        .get("motif")
        .and_then(|v| v.as_str())
        .unwrap_or("carres")
        .to_string();
    match motif.as_str() {
        "carres" | "ronds" | "traits_v" | "traits_h" => {}
        _ => return Err(invalid("motif", "carrés, ronds, traits verticaux ou horizontaux")),
    }
    let lignes = int_field(parsed, "lignes", 5)?;
    let colonnes = int_field(parsed, "colonnes", 5)?;
    if !(1..=20).contains(&lignes) {
        return Err(invalid("lignes", "entre 1 et 20"));
    }
    if !(1..=20).contains(&colonnes) {
        return Err(invalid("colonnes", "entre 1 et 20"));
    }
    if lignes * colonnes > 120 {
        return Err(invalid("lignes", "trop d'éléments (max 120) — baisse lignes ou colonnes"));
    }
    let zone = parsed
        .get("zone")
        .and_then(|v| v.as_str())
        .unwrap_or("toute")
        .to_string();
    let marge = number_field(parsed, "marge", 1.0)?;
    if !(0.0..=20.0).contains(&marge) {
        return Err(invalid("marge", "entre 0 et 20 mm"));
    }
    let fusion = parsed
        .get("fusion")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    Ok(Settings {
        body,
        point,
        index,
        kind,
        mode,
        profondeur,
        motif,
        lignes,
        colonnes,
        zone,
        marge,
        fusion,
    })
}

fn face_info(body: &str, index: u64) -> Result<Value, PluginError> {
    let faces = run("model.faces", json!({"body": body}))?;
    let list = faces
        .get("faces")
        .and_then(|v| v.as_array())
        .ok_or_else(|| invalid("face", "ce corps n'a pas de face"))?;
    list.iter()
        .find(|face| face.get("index").and_then(|v| v.as_u64()) == Some(index))
        .cloned()
        .ok_or_else(|| invalid("face", "face introuvable sur ce corps"))
}

fn face_kind_of(face: &Value) -> Result<FaceKind, PluginError> {
    match face.get("surface_type").and_then(|v| v.as_str()).unwrap_or("") {
        "plane" => Ok(FaceKind::Plane),
        "cylinder" => Ok(FaceKind::Cylinder),
        "cone" => Err(invalid(
            "face",
            "un cône / chanfrein de filet ne reçoit pas de grip — choisis le dessus plan ou la paroi cylindrique lisse",
        )),
        "other" => Err(invalid(
            "face",
            "cette face ressemble à un filetage — pas de grip sur un filet",
        )),
        other => Err(invalid(
            "face",
            format!("type de face non supporté ({other}) — plane ou cylindre"),
        )),
    }
}

/// Refuse the helical / broken thread surfaces, not every body that happens to have a thread.
fn ensure_face_allows_grip(body: &str, face: &Value) -> Result<(), PluginError> {
    let kind = face.get("surface_type").and_then(|v| v.as_str()).unwrap_or("");
    let exact = face.get("exact").and_then(|v| v.as_bool()).unwrap_or(true);
    let name = face
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();

    if kind == "other"
        || name.contains("thread")
        || name.contains("filet")
        || name.contains("coil")
        || name.contains("fdm90")
    {
        return Err(invalid(
            "face",
            "pas de grip sur un filetage — choisis une face plane ou une paroi cylindrique lisse",
        ));
    }

    // Fragmented cylinder bands are almost always the thread groove.
    if kind == "cylinder" && !exact && body_has_thread_metadata(body) {
        return Err(invalid(
            "face",
            "pas de grip sur le filetage — choisis la paroi lisse ou le dessus plan",
        ));
    }

    // Cylinder whose radius matches the recorded thread nominal (± jeu).
    if kind == "cylinder" {
        if let Some(radius) = face
            .pointer("/cylinder/radius")
            .and_then(|v| v.as_f64())
        {
            if let Some((nominal, jeu)) = thread_nominal_for(body) {
                let major = nominal / 2.0;
                if (radius - major).abs() < jeu + 0.35 {
                    // Still allow a smooth exact outer wall that is clearly larger than the thread.
                    if !exact || radius <= major + jeu + 0.05 {
                        return Err(invalid(
                            "face",
                            "pas de grip sur le filetage — choisis une autre face",
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn body_has_thread_metadata(body: &str) -> bool {
    let Ok(meta) = run("document.metadata", json!({})) else {
        return false;
    };
    let text = meta.to_string().to_lowercase();
    let body_l = body.to_lowercase();
    text.contains(&body_l)
        && (text.contains("thread") || text.contains("filet") || text.contains("nominal") || text.contains("fdm"))
}

fn thread_nominal_for(body: &str) -> Option<(f64, f64)> {
    let meta = run("document.metadata", json!({})).ok()?;
    // filetage-fdm-modifie stores per-body records
    if let Some(map) = meta.pointer("/io.filetage-fdm-modifie.filetages").and_then(|v| v.as_object()) {
        if let Some(rec) = map.get(body) {
            let nominal = rec.get("nominal")?.as_f64()?;
            let jeu = rec.get("clearance").and_then(|v| v.as_f64()).unwrap_or(0.1);
            return Some((nominal, jeu));
        }
    }
    None
}

struct DiskClip {
    cx: f64,
    cy: f64,
    radius: f64,
}

fn disk_clip_of(sketch: &Value, marge: f64) -> Option<DiskClip> {
    let curves = sketch.get("curves")?.as_array()?;
    if curves.len() != 1 {
        return None;
    }
    let curve = &curves[0];
    if curve.get("type").and_then(|v| v.as_str()) != Some("circle") {
        return None;
    }
    let radius = curve.get("radius")?.as_f64()?;
    let (cx, cy) = point_of(curve.get("center_at")).or_else(|| point_of(curve.get("center")))?;
    let usable = radius - marge;
    if usable < 1.0 {
        return None;
    }
    Some(DiskClip {
        cx,
        cy,
        radius: usable,
    })
}

fn fits_clip(clip: Option<&DiskClip>, x: f64, y: f64, reach: f64) -> bool {
    let Some(clip) = clip else {
        return true;
    };
    (x - clip.cx).hypot(y - clip.cy) + reach <= clip.radius + 1e-6
}

fn draw_pattern(
    sketch: &Value,
    set: &Settings,
    minx: f64,
    miny: f64,
    maxx: f64,
    maxy: f64,
    clip: Option<&DiskClip>,
) -> Result<u32, PluginError> {
    let left = minx + set.marge;
    let right = maxx - set.marge;
    let bottom = miny + set.marge;
    let top = maxy - set.marge;
    let usable_w = right - left;
    let usable_h = top - bottom;
    if usable_w < 1.0 || usable_h < 1.0 {
        return Err(invalid("marge", "marge trop grande pour cette face"));
    }

    match set.motif.as_str() {
        "carres" | "ronds" => {
            let cols = set.colonnes.max(1);
            let rows = set.lignes.max(1);
            let cell_w = usable_w / cols as f64;
            let cell_h = usable_h / rows as f64;
            let size = cell_w.min(cell_h) * 0.55;
            if size < 0.35 {
                return Err(invalid(
                    "lignes",
                    "éléments trop petits — baisse le nombre de lignes/colonnes ou la marge",
                ));
            }
            let half = size / 2.0;
            let reach = if set.motif == "carres" {
                half * 1.42
            } else {
                half
            };
            let mut count = 0u32;
            for row in 0..rows {
                for col in 0..cols {
                    let cx = left + (col as f64 + 0.5) * cell_w;
                    let cy = bottom + (row as f64 + 0.5) * cell_h;
                    if !fits_clip(clip, cx, cy, reach) {
                        continue;
                    }
                    if set.motif == "carres" {
                        run(
                            "sketch.rectangle.two_point",
                            json!({
                                "sketch": sketch,
                                "p0": [cx - half, cy - half],
                                "p1": [cx + half, cy + half],
                                "connect": false
                            }),
                        )?;
                    } else {
                        run(
                            "sketch.circle.center",
                            json!({
                                "sketch": sketch,
                                "center": [cx, cy],
                                "radius": half,
                                "connect": false
                            }),
                        )?;
                    }
                    count += 1;
                }
            }
            Ok(count)
        }
        "traits_v" => {
            let n = set.colonnes.max(1);
            let pitch = usable_w / n as f64;
            let thickness = (pitch * 0.35).clamp(0.25, 1.5);
            let half = thickness / 2.0;
            let mut count = 0u32;
            for i in 0..n {
                let cx = left + (i as f64 + 0.5) * pitch;
                let (y0, y1) = match clip {
                    Some(disk) => {
                        let dx = (cx - disk.cx).abs();
                        if dx + half >= disk.radius {
                            continue;
                        }
                        let span = (disk.radius * disk.radius - dx * dx).sqrt();
                        (disk.cy - span, disk.cy + span)
                    }
                    None => (bottom, top),
                };
                if y1 - y0 < 1.0 {
                    continue;
                }
                run(
                    "sketch.rectangle.two_point",
                    json!({
                        "sketch": sketch,
                        "p0": [cx - half, y0],
                        "p1": [cx + half, y1],
                        "connect": false
                    }),
                )?;
                count += 1;
            }
            Ok(count)
        }
        "traits_h" => {
            let n = set.lignes.max(1);
            let pitch = usable_h / n as f64;
            let thickness = (pitch * 0.35).clamp(0.25, 1.5);
            let half = thickness / 2.0;
            let mut count = 0u32;
            for i in 0..n {
                let cy = bottom + (i as f64 + 0.5) * pitch;
                let (x0, x1) = match clip {
                    Some(disk) => {
                        let dy = (cy - disk.cy).abs();
                        if dy + half >= disk.radius {
                            continue;
                        }
                        let span = (disk.radius * disk.radius - dy * dy).sqrt();
                        (disk.cx - span, disk.cx + span)
                    }
                    None => (left, right),
                };
                if x1 - x0 < 1.0 {
                    continue;
                }
                run(
                    "sketch.rectangle.two_point",
                    json!({
                        "sketch": sketch,
                        "p0": [x0, cy - half],
                        "p1": [x1, cy + half],
                        "connect": false
                    }),
                )?;
                count += 1;
            }
            Ok(count)
        }
        _ => Err(invalid("motif", "motif inconnu")),
    }
}

fn bounds_of(sketch: &Value) -> Result<(f64, f64, f64, f64), PluginError> {
    let mut minx = f64::MAX;
    let mut miny = f64::MAX;
    let mut maxx = f64::MIN;
    let mut maxy = f64::MIN;
    let mut any = false;
    let Some(curves) = sketch.get("curves").and_then(|v| v.as_array()) else {
        return Err(invalid("face", "le contour de la face n'a pas été lu"));
    };
    for curve in curves {
        // Circles from a projected disk use `center_at` + `radius` (center is often an id string).
        for key in ["start_at", "end_at", "center", "center_at", "mid_at"] {
            if let Some((x, y)) = point_of(curve.get(key)) {
                minx = minx.min(x);
                miny = miny.min(y);
                maxx = maxx.max(x);
                maxy = maxy.max(y);
                any = true;
            }
        }
        if let Some(radius) = curve.get("radius").and_then(|v| v.as_f64()) {
            let center = point_of(curve.get("center_at")).or_else(|| point_of(curve.get("center")));
            if let Some((x, y)) = center {
                minx = minx.min(x - radius);
                miny = miny.min(y - radius);
                maxx = maxx.max(x + radius);
                maxy = maxy.max(y + radius);
                any = true;
            }
        }
    }
    if !any {
        return Err(invalid("face", "le contour de la face n'a pas été lu"));
    }
    Ok((minx, miny, maxx, maxy))
}

fn point_of(value: Option<&Value>) -> Option<(f64, f64)> {
    let value = value?;
    let pair = value.as_array()?;
    Some((pair.first()?.as_f64()?, pair.get(1)?.as_f64()?))
}

fn curve_ids(sketch: &Value) -> Vec<String> {
    sketch
        .get("curves")
        .and_then(|v| v.as_array())
        .map(|curves| {
            curves
                .iter()
                .filter_map(|curve| curve.get("id").and_then(|v| v.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn fresh_sketch(base: &str) -> Result<String, PluginError> {
    fresh_name(base, NameKind::Sketch)
}

fn fresh_feature(base: &str) -> Result<String, PluginError> {
    fresh_name(base, NameKind::Feature)
}

enum NameKind {
    Sketch,
    Feature,
}

fn fresh_name(base: &str, kind: NameKind) -> Result<String, PluginError> {
    let design = run(
        "document.inspect",
        json!({"timeline": true, "bodies": false, "measure": false}),
    )?;
    let mut names: Vec<String> = design
        .get("sketches")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("name").and_then(|v| v.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if let Some(timeline) = design.get("timeline").and_then(|v| v.as_array()) {
        for item in timeline {
            if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                names.push(name.to_string());
            }
        }
    }
    let label = match kind {
        NameKind::Sketch => "esquisses",
        NameKind::Feature => "features",
    };
    if !names.iter().any(|name| name == base) {
        return Ok(base.to_string());
    }
    for index in 2..80 {
        let candidate = format!("{base} {index}");
        if !names.iter().any(|name| name == &candidate) {
            return Ok(candidate);
        }
    }
    Err(invalid(label, format!("trop de {label} Grip déjà présentes")))
}

fn number_field(parsed: &Value, key: &str, default: f64) -> Result<f64, PluginError> {
    match parsed.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(value) => value.as_f64().ok_or_else(|| invalid(key, "nombre attendu")),
    }
}

fn int_field(parsed: &Value, key: &str, default: u32) -> Result<u32, PluginError> {
    match parsed.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(value) => {
            let n = value
                .as_u64()
                .or_else(|| value.as_f64().map(|f| f.round() as u64))
                .ok_or_else(|| invalid(key, "nombre entier attendu"))?;
            Ok(n as u32)
        }
    }
}

fn run(command: &str, args: Value) -> Result<Value, PluginError> {
    match commands::run(command, &args.to_string()) {
        Ok(reply) => Ok(serde_json::from_str(&reply).unwrap_or(Value::String(reply))),
        Err(PluginError::CommandFailed(failure)) => Err(invalid(
            command,
            format!("{} : {}", failure.command, failure.reason),
        )),
        Err(PluginError::PermissionDenied(reason)) => Err(invalid(command, reason)),
        Err(other) => Err(other),
    }
}

fn invalid(field: &str, reason: impl ToString) -> PluginError {
    PluginError::InvalidInput(FieldFailure {
        field: field.into(),
        reason: reason.to_string(),
    })
}

export!(Plugin);
