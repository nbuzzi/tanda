//! Reading the shape of a model from the text of an OBJ file, which every program for 3D writes. Only the shape and the names of the
//! materials: a face of more than 3 corners is cut into triangles around its first one, which is right for a face without a dent.
use crate::{bad, MAX_ITEMS};
use std::sync::Arc;
use tanda_core::value::Record;
use tanda_core::{Error, Type, Value};

/// What says nothing about the shape: places in a picture, directions for light, groups and smoothing, the file of the materials, and
/// lines and points, which are no surface
const PASSED_OVER: [&str; 9] = ["vt", "vn", "vp", "o", "g", "s", "mtllib", "l", "p"];

type Point = [f64; 3];

/// Three points and one material for each triangle
pub fn read(text: &str) -> Result<(Vec<Point>, Vec<Arc<str>>), Error> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (mut places, mut points, mut materials): (Vec<Point>, Vec<Point>, Vec<Arc<str>>) = (vec![], vec![], vec![]);
    let mut material: Arc<str> = "".into();
    for (at, line) in text.lines().enumerate() {
        let wrong = |what: String| bad(format!("OBJ line {}: {what}", at + 1));
        let mut words = line.split('#').next().unwrap_or("").split_whitespace();
        match words.next() {
            None => {}
            Some("v") => {
                let mut point = [0.0; 3];
                for c in &mut point {
                    let word = words.next().ok_or_else(|| wrong("a point has 3 numbers".into()))?;
                    let number = word.parse::<f64>().ok().filter(|n| n.is_finite());
                    *c = number.ok_or_else(|| wrong(format!("{} is no number", short(word))))?;
                }
                if places.len() >= MAX_ITEMS {
                    return Err(Error::new("R009", format!("a model with more than {MAX_ITEMS} points")));
                }
                // What may follow is a weight or a color, which a shape does not have.
                places.push(point);
            }
            Some("usemtl") => material = words.collect::<Vec<_>>().join(" ").into(),
            Some("f") => {
                let mut corners = vec![];
                for word in words {
                    // `7`, `7/2`, `7//3` or `7/2/3`: the first number is the point. A negative one counts back from the last one.
                    let number = word.split('/').next().unwrap_or("").parse::<i64>().ok();
                    let place = number.and_then(|n| match n {
                        1.. => usize::try_from(n - 1).ok(),
                        0 => None,
                        _ => usize::try_from(n.unsigned_abs()).ok().and_then(|back| places.len().checked_sub(back)),
                    });
                    let point = place.and_then(|place| places.get(place));
                    let missing = || wrong(format!("there is no point {} among the {} before this face", short(word), places.len()));
                    corners.push(*point.ok_or_else(missing)?);
                }
                if corners.len() < 3 {
                    return Err(wrong(format!("a face has 3 corners or more, and not {}", corners.len())));
                }
                for two in corners[1..].windows(2) {
                    if points.len() + 3 > MAX_ITEMS {
                        return Err(Error::new("R009", format!("a model with more than {} triangles", MAX_ITEMS / 3)));
                    }
                    points.extend([corners[0], two[0], two[1]]);
                    materials.push(material.clone());
                }
            }
            Some(word) if PASSED_OVER.contains(&word) => {}
            Some(word) => return Err(wrong(format!("{} is not read here: only points, faces and materials", short(word)))),
        }
    }
    Ok((points, materials))
}

/// A word of the file for a message, which may be long
fn short(word: &str) -> String {
    let start: String = word.chars().take(20).collect();
    format!("\"{start}{}\"", if start.len() < word.len() { "..." } else { "" })
}

/// The record `Obj`
pub fn value(text: &str) -> Result<Value, Error> {
    let (points, materials) = read(text)?;
    let point = |p: Point| Value::Tuple(Arc::new(p.map(Value::Float).to_vec()));
    let points = Value::list(points.into_iter().map(point).collect());
    let materials = Value::list(materials.into_iter().map(Value::Str).collect());
    let names: Arc<[Arc<str>]> = match tanda_core::types::record("Obj") {
        Some(Type::Record(shape)) => shape.fields.iter().map(|(name, _)| name.clone()).collect(),
        _ => Arc::from([]),
    };
    Ok(Value::Record(Arc::new(Record { name: Some("Obj".into()), names, fields: vec![points, materials] })))
}
