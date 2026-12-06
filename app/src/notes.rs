//! Your notes on a game in Review: parts you marked (a mistake, or a good play) and drawings on the
//! video at a moment. Kept with the game (in the library index and its sidecar file), sent only with
//! that game's Review data. Everything is checked and bounded here, whatever the page sends.

use serde_json::{json, Map, Value};

const MAX_NOTES: usize = 300;
const MAX_STROKES: usize = 60;
const MAX_POINTS: usize = 800; // numbers per stroke (x, y pairs)
const KINDS: [&str; 3] = ["mistake", "good", "draw"];

fn color(v: &Value) -> String {
    v.as_str().filter(|c| c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit()))
        .unwrap_or("#ff453a").to_string()
}

fn text(v: &Value, max: usize) -> String {
    v.as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_string()
}

fn time(v: &Value) -> Option<f64> { v.as_f64().filter(|t| t.is_finite() && *t >= 0.0 && *t < 86400.0).map(|t| (t * 100.0).round() / 100.0) }

/// One stroke: points as 0..1 of the video's picture, a color, a width, and whether it ends in an arrow.
fn stroke(v: &Value) -> Option<Value> {
    let p: Vec<f64> = v["p"].as_array()?.iter().take(MAX_POINTS).filter_map(Value::as_f64)
        .filter(|x| x.is_finite()).map(|x| (x.clamp(0.0, 1.0) * 1000.0).round() / 1000.0).collect();
    if p.len() < 4 { return None; }
    let p = if p.len() % 2 == 1 { p[..p.len() - 1].to_vec() } else { p };
    Some(json!({"p": p, "c": color(&v["c"]), "w": v["w"].as_f64().unwrap_or(4.0).clamp(1.0, 16.0).round(), "a": v["a"] == true}))
}

/// The notes as they're kept: unknown fields dropped, sizes bounded, sorted by time.
pub fn clean(v: &Value) -> Vec<Value> {
    let mut out: Vec<Value> = v.as_array().into_iter().flatten().take(MAX_NOTES).filter_map(|n| {
        let kind = n["kind"].as_str().filter(|k| KINDS.contains(k))?;
        let t = time(&n["t"])?;
        let mut o = Map::new();
        let id: String = n["id"].as_str().unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric()).take(24).collect();
        o.insert("id".into(), json!(if id.is_empty() { format!("n{}", (t * 100.0) as u64) } else { id }));
        o.insert("kind".into(), json!(kind));
        o.insert("t".into(), json!(t));
        o.insert("text".into(), json!(text(&n["text"], 200)));
        if kind == "draw" {
            let strokes: Vec<Value> = n["strokes"].as_array().into_iter().flatten().take(MAX_STROKES).filter_map(stroke).collect();
            if strokes.is_empty() { return None; }
            o.insert("strokes".into(), json!(strokes));
        } else if let Some(end) = time(&n["end"]).filter(|e| *e > t && *e - t <= 600.0) {
            o.insert("end".into(), json!(end));
        }
        Some(Value::Object(o))
    }).collect();
    out.sort_by(|a, b| a["t"].as_f64().unwrap_or(0.0).total_cmp(&b["t"].as_f64().unwrap_or(0.0)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_checked_and_bounded() {
        let n = clean(&json!([
            {"id": "a1", "kind": "mistake", "t": 42.5, "end": 51.0, "text": "Bad positioning\u{7}", "evil": "<script>"},
            {"kind": "draw", "t": 10.0, "strokes": [{"p": [0.1, 0.2, 1.5, -3.0, 0.5], "c": "red", "w": 99, "a": true}, {"p": [0.1]}]},
            {"kind": "hack", "t": 1.0}, {"kind": "good", "t": -5}, {"kind": "good", "t": 5.0, "end": 2.0},
            {"kind": "draw", "t": 3.0, "strokes": []},
        ]));
        assert_eq!(n.len(), 3);
        assert_eq!(n[0]["t"], 5.0);
        assert!(n[0].get("end").is_none()); // an end before the start is dropped
        assert_eq!(n[1]["strokes"][0], json!({"p": [0.1, 0.2, 1.0, 0.0], "c": "#ff453a", "w": 16.0, "a": true}));
        assert_eq!(n[2], json!({"id": "a1", "kind": "mistake", "t": 42.5, "end": 51.0, "text": "Bad positioning"}));
        assert!(clean(&json!("nope")).is_empty());
    }
}
