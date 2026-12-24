//! Every builtin that has no entry of its own. Those in `quick` work on the values as they lie in memory; for all others the arguments
//! are converted, `crates/std` or the host does the work, and the result is converted back.
use crate::border;
use crate::context::{Call, Context};
use crate::errors::{guard, Fault};
use crate::layout::{Kind, Ty, Types};
use crate::limits;
use crate::object::*;
use crate::quick::{self, Change, Quick};
use crate::words::{fault, nested, too_large};
use std::sync::OnceLock;
use tanda_core::builtins::{cost, Cost, Run, ALL};
use tanda_core::Value;
use tanda_std::Lib;

/// What is known about a builtin before it is called
struct Known {
    name: &'static str,
    run: Run,
    cost: Cost,
    lib: Option<Lib>,
    quick: Option<Quick>,
    change: Option<Change>,
}

fn known(id: u16) -> &'static Known {
    static ALL_KNOWN: OnceLock<Vec<Known>> = OnceLock::new();
    let all = ALL_KNOWN.get_or_init(|| {
        let one = |b: &tanda_core::builtins::Builtin| Known {
            name: b.name,
            run: b.run,
            cost: cost(b.name),
            lib: tanda_std::lookup(b.name),
            quick: quick::ALL.iter().find(|(name, _)| *name == b.name).map(|(_, f)| *f),
            change: quick::CHANGES.iter().find(|(name, _)| *name == b.name).map(|(_, f)| *f),
        };
        ALL.iter().map(one).collect()
    });
    &all[id as usize]
}

/// The weight of a value, as in SPEC.md, section 7: what it costs in steps to do something with all of it.
///
/// # Safety
/// There is a value of this type.
pub unsafe fn weight(types: &Types, ty: Ty, at: At) -> usize {
    unsafe {
        match types.get(ty).kind {
            Kind::Str | Kind::Bytes => len(pointer(at, 0)) / 1024,
            Kind::List(_) => len(pointer(at, 0)) / 32,
            Kind::Map(_) => len(pointer(at, 0)) / 16,
            Kind::Json => crate::json::weight(&*crate::json::value(pointer(at, 0))),
            _ => 0,
        }
    }
}

/// The weight of all arguments
unsafe fn weights(types: &Types, call: &Call, args: At) -> usize {
    match &types.get(call.args).kind {
        Kind::Fields(fields) => fields.iter().map(|f| unsafe { weight(types, f.ty, args.add(f.at as usize)) }).sum(),
        _ => 0,
    }
}

/// Refuses a result that is larger than the limits.
unsafe fn fits(c: &Context, ty: Ty, at: At) -> Result<(), Fault> {
    unsafe {
        match c.tables.types.get(ty).kind {
            Kind::Str | Kind::Bytes => c.fits_bytes(len(pointer(at, 0))),
            Kind::List(_) | Kind::Map(_) => c.fits_items(len(pointer(at, 0))),
            Kind::Json => match &*crate::json::value(pointer(at, 0)) {
                Value::Str(text) => c.fits_bytes(text.len()),
                Value::Bytes(bytes) => c.fits_bytes(bytes.len()),
                Value::List(items) => c.fits_items(items.len()),
                Value::Map(map) => c.fits_items(map.len()),
                _ => Ok(()),
            },
            _ => Ok(()),
        }
    }
}

/// The arguments as values. The functions among them are held until `let_go`.
unsafe fn values(c: &mut Context, call: &Call, args: At) -> Vec<Value> {
    let tables = c.tables;
    match &tables.types.get(call.args).kind {
        Kind::Fields(fields) => unsafe { border::read_fields(c, fields, args) },
        _ => vec![],
    }
}

/// See `abi::ALL`, like every `extern` function here.
///
/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn builtin(c: *mut Context, call: u64, args: u64, result: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let tables = c.tables;
            let call = &tables.calls[call as usize];
            let (args, to, known) = (args as At, result as At, known(call.id));
            let quick = match known.quick {
                Some(quick) => quick(c, call, args, to)?,
                None => false,
            };
            if !quick {
                let result = convert(c, call, known, args, to);
                c.let_go();
                result?;
            }
            if let Err(error) = finish(c, call, known, args, to) {
                border::release(c, call.result, to);
                return Err(error);
            }
            Ok(0)
        })
    }
}

/// Steps and limits, when the result is there.
unsafe fn finish(c: &mut Context, call: &Call, known: &Known, args: At, to: At) -> Result<(), Fault> {
    let types = &c.tables.types;
    unsafe {
        fits(c, call.result, to)?;
        if known.cost != Cost::Free {
            limits::pay(c, (weights(types, call, args) + weight(types, call.result, to)) as u64)?;
        }
    }
    if known.run == Run::Host {
        limits::look(c)?;
    }
    Ok(())
}

unsafe fn convert(c: &mut Context, call: &Call, known: &Known, args: At, to: At) -> Result<(), Fault> {
    unsafe {
        let args = values(c, call, args);
        let value = match (known.run, known.lib) {
            (Run::Pure, Some(Lib::Pure(run))) => run(&args, &call.types)?,
            (Run::Host, _) => c.host.call(known.name, &args, &call.types)?,
            _ => return Err(fault(&format!("a builtin that does not call or change anything, not {}", known.name))),
        };
        border::write(c, call.result, &value, to)
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn builtin_change(c: *mut Context, call: u64, place: u64, args: u64, result: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let tables = c.tables;
            let call = &tables.calls[call as usize];
            let (place, args, to, known) = (place as At, args as At, result as At, known(call.id));
            let ty = call.place.ok_or_else(|| fault("a place that changes"))?;
            let types = &tables.types;
            let price = if known.cost == Cost::Place { weight(types, ty, place) } else { 0 };
            match (known.change, known.lib) {
                (Some(change), _) => change(c, call, ty, place, args, to)?,
                (None, Some(Lib::Change(run))) if matches!(types.get(ty).kind, Kind::Json) => {
                    let args = values(c, call, args);
                    let shared = owners(pointer(place, 0)) != 1;
                    let root = crate::json::own(c, place)?;
                    if shared {
                        limits::hurry(c, crate::json::weight(root) as u64);
                    }
                    let value = run(root, &args)?;
                    if known.name == "json.set" {
                        nested(root)?;
                    }
                    border::write(c, call.result, &value, to)?;
                }
                _ => return Err(fault(&format!("a builtin that changes something, not {}", known.name))),
            }
            let done = match fits_place(c, ty, place) {
                Ok(()) if known.cost == Cost::Free => Ok(()),
                Ok(()) => limits::pay(c, (price + weights(types, call, args) + weight(types, call.result, to)) as u64).map_err(Fault::from),
                Err(error) => Err(error),
            };
            if done.is_err() {
                border::release(c, call.result, to);
            }
            done.map(|()| 0)
        })
    }
}

/// The interpreter looks at the lists and maps that change, and not at Json text.
unsafe fn fits_place(c: &Context, ty: Ty, place: At) -> Result<(), Fault> {
    let limit = c.limits.items;
    let items = unsafe {
        match c.tables.types.get(ty).kind {
            Kind::List(_) | Kind::Map(_) => len(pointer(place, 0)),
            Kind::Json => match &*crate::json::value(pointer(place, 0)) {
                Value::List(items) => items.len(),
                Value::Map(map) => map.len(),
                _ => 0,
            },
            _ => 0,
        }
    };
    if items > limit {
        return Err(too_large(limit));
    }
    Ok(())
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn print(c: *mut Context, value: u64, ty: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let (at, ty) = (value as At, ty as Ty);
            let types = &c.tables.types;
            if let Kind::Str = types.get(ty).kind {
                c.host.print(text(pointer(at, 0)));
            } else {
                let value = border::read(c, ty, at);
                c.host.print(&tanda_std::text(&value));
                c.let_go();
            }
            limits::pay(c, weight(types, ty, at) as u64)?;
            Ok(0)
        })
    }
}

/// Copies a value for one more owner.
///
/// # Safety
/// There is a value of this type and room for another one.
pub unsafe fn share(types: &Types, ty: Ty, from: At, to: At) {
    unsafe {
        copy(from, to, types.get(ty).size as usize);
        retain_value(types, ty, to);
    }
}
