//! Reading the shape of a model from the text of an OBJ file, which every program for 3D writes. Only the shape, the places in a picture
//! and the names of the materials: a face of more than 3 corners is cut into triangles around its first one, which is right for a face without a dent.
use crate::{bad, MAX_ITEMS};
use std::sync::Arc;
use tanda_core::value::Record;
use tanda_core::{Error, Type, Value};

/// What says nothing about the shape: directions for light, groups and smoothing, the file of the materials, and lines and points,
/// which are no surface
const PASSED_OVER: [&str; 8] = ["vn", "vp", "o", "g", "s", "mtllib", "l", "p"];

type Point = [f64; 3];
/// A place in a picture: to the right and up, from 0 to 1 across all of it
type Place = [f64; 2];

/// Three points and one material for each triangle. There is a place in a picture for each point, or for none: when a corner of a face
/// names none, nobody knows where in a picture it lies.
pub struct Shape {
    pub points: Vec<Point>,
    pub uvs: Vec<Place>,
    pub materials: Vec<Arc<str>>,
}

pub fn read(text: &str) -> Result<Shape, Error> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (mut places, mut points, mut materials): (Vec<Point>, Vec<Point>, Vec<Arc<str>>) = (vec![], vec![], vec![]);
    let (mut pictured, mut uvs, mut all_pictured): (Vec<Place>, Vec<Place>, bool) = (vec![], vec![], true);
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
            Some("vt") => {
                let mut number = |word: &str| {
                    word.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(|| wrong(format!("{} is no number", short(word))))
                };
                let across = words.next().ok_or_else(|| wrong("a place in a picture has 1 number or more".into()))?;
                // The format says that the second number is 0 when it is not there. A third one is of pictures with depth.
                let place = [number(across)?, words.next().map_or(Ok(0.0), &mut number)?];
                if pictured.len() >= MAX_ITEMS {
                    return Err(Error::new("R009", format!("a model with more than {MAX_ITEMS} places in a picture")));
                }
                pictured.push(place);
            }
            Some("usemtl") => material = words.collect::<Vec<_>>().join(" ").into(),
            Some("f") => {
                let mut corners: Vec<(Point, Option<Place>)> = vec![];
                for word in words {
                    // `7`, `7/2`, `7//3` or `7/2/3`: the point, then the place in a picture. A negative one counts back from the last one.
                    let mut parts = word.split('/');
                    let number = parts.next().unwrap_or("");
                    let point = nth(&places, number)
                        .ok_or_else(|| wrong(format!("there is no point {} among the {} before this face", short(word), places.len())))?;
                    let place = match parts.next() {
                        None | Some("") => None,
                        Some(number) => Some(nth(&pictured, number).ok_or_else(|| {
                            let before = pictured.len();
                            wrong(format!("there is no place in a picture {} among the {before} before this face", short(number)))
                        })?),
                    };
                    corners.push((point, place));
                }
                if corners.len() < 3 {
                    return Err(wrong(format!("a face has 3 corners or more, and not {}", corners.len())));
                }
                for two in corners[1..].windows(2) {
                    if points.len() + 3 > MAX_ITEMS {
                        return Err(Error::new("R009", format!("a model with more than {} triangles", MAX_ITEMS / 3)));
                    }
                    for (point, place) in [corners[0], two[0], two[1]] {
                        points.push(point);
                        all_pictured &= place.is_some();
                        uvs.extend(place);
                    }
                    materials.push(material.clone());
                }
            }
            Some(word) if PASSED_OVER.contains(&word) => {}
            Some(word) => return Err(wrong(format!("{} is not read here: only points, faces and materials", short(word)))),
        }
    }
    if !all_pictured {
        uvs.clear();
    }
    Ok(Shape { points, uvs, materials })
}

/// The one that a face names: from 1 on, or from -1 back
fn nth<T: Copy>(all: &[T], number: &str) -> Option<T> {
    let at = match number.parse::<i64>().ok()? {
        0 => return None,
        n @ 1.. => usize::try_from(n - 1).ok()?,
        n => all.len().checked_sub(usize::try_from(n.unsigned_abs()).ok()?)?,
    };
    all.get(at).copied()
}

/// A word of the file for a message, which may be long
fn short(word: &str) -> String {
    let start: String = word.chars().take(20).collect();
    format!("\"{start}{}\"", if start.len() < word.len() { "..." } else { "" })
}

/// The record `Obj`
pub fn value(text: &str) -> Result<Value, Error> {
    let Shape { points, uvs, materials } = read(text)?;
    let place = |p: Place| Value::Tuple(Arc::new(p.map(Value::Float).to_vec()));
    let uvs = Value::list(uvs.into_iter().map(place).collect());
    let point = |p: Point| Value::Tuple(Arc::new(p.map(Value::Float).to_vec()));
    let points = Value::list(points.into_iter().map(point).collect());
    let materials = Value::list(materials.into_iter().map(Value::Str).collect());
    let names: Arc<[Arc<str>]> = match tanda_core::types::record("Obj") {
        Some(Type::Record(shape)) => shape.fields.iter().map(|(name, _)| name.clone()).collect(),
        _ => Arc::from([]),
    };
    Ok(Value::Record(Arc::new(Record { name: Some("Obj".into()), names, fields: vec![points, materials, uvs] })))
}
