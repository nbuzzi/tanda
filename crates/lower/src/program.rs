//! The whole program: which functions are needed, the doors that lead to them, and the code of function values.
use crate::func::{Exit, Fun, NO_VAR, V};
use crate::live::Live;
use crate::ssa::Ssa;
use crate::{Entry, Lowered, Options, Unsupported, What};
use std::collections::HashMap;
use tanda_core::hir::{self, Expr, Lambda};
use tanda_core::{Span, Type};
use tanda_ir::object::INFO;
use tanda_ir::{End, Func, Item, Mem, Module, Op, Sig, Val};
use tanda_rt::layout::{objects, Kind, Ty};
use tanda_rt::{abi, Check, Tables};

enum Job<'e> {
    Func(u32, &'e hir::Func),
    Lambda { index: u32, lambda: &'e Lambda, params: Vec<Ty>, captured: Ty, result: Ty },
}

pub struct Lower<'e> {
    hir: &'e hir::Program,
    pub module: Module,
    pub tables: Tables,
    /// The data of each text that is written in the program
    pub texts: HashMap<String, u32>,
    runtime: HashMap<String, u32>,
    /// The function of the module for each function of the program, and the object for its use as a value
    funcs: Vec<Option<u32>>,
    values: Vec<Option<u32>>,
    queue: Vec<Job<'e>>,
    refused: Option<Unsupported>,
    /// Functions that give a box one owner, by its type
    own_box: HashMap<Ty, u32>,
}

pub fn lower(hir: &hir::Program, options: &Options) -> Result<Lowered, Unsupported> {
    let mut up = Lower {
        hir,
        module: Module::default(),
        tables: Tables::default(),
        texts: HashMap::new(),
        runtime: HashMap::new(),
        funcs: vec![None; hir.funcs.len()],
        values: vec![None; hir.funcs.len()],
        queue: vec![],
        refused: None,
        own_box: HashMap::new(),
    };
    // `release` calls it by its name.
    up.runtime(tanda_ir::DROP);
    let mut entries = vec![];
    let main = up.new_func();
    up.queue.push(Job::Func(main, &hir.main));
    entries.push(up.door(What::Main, main, &hir.main));
    if options.functions {
        for (i, f) in hir.funcs.iter().enumerate() {
            let index = up.func(i as u32);
            entries.push(up.door(What::Function(i as u32), index, f));
        }
    }
    if options.tests {
        for (i, (_, f)) in hir.tests.iter().enumerate() {
            let index = up.new_func();
            up.queue.push(Job::Func(index, f));
            entries.push(up.door(What::Test(i as u32), index, f));
        }
    }
    while let Some(job) = up.queue.pop() {
        match job {
            Job::Func(index, f) => up.function(index, f),
            Job::Lambda { index, lambda, params, captured, result } => up.lambda(index, lambda, &params, captured, result),
        }
        if let Some(refused) = up.refused.take() {
            return Err(refused);
        }
    }
    Ok(Lowered { module: up.module, tables: up.tables, entries })
}

/// A name that the text form of the IR can hold. The number keeps two of them apart.
fn clean(index: u32, name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    format!("f{index}.{name}")
}

impl<'e> Lower<'e> {
    pub fn refuse(&mut self, what: &str, span: Span) {
        self.refused.get_or_insert_with(|| Unsupported::new(what, Some(span)));
    }

    pub fn runtime(&mut self, name: &str) -> u32 {
        if let Some(index) = self.runtime.get(name) {
            return *index;
        }
        self.module.runtime.push(abi::declare(name).unwrap_or_else(|| panic!("the runtime has no function {name}")));
        let index = self.module.runtime.len() as u32 - 1;
        self.runtime.insert(name.to_string(), index);
        index
    }

    /// The registers of a value
    pub fn regs(&self, ty: Ty) -> Vec<tanda_ir::Type> {
        self.tables.types.get(ty).parts.iter().map(|p| p.mem.ty()).collect()
    }
    fn all_regs(&self, types: &[Ty]) -> Vec<tanda_ir::Type> {
        types.iter().flat_map(|ty| self.regs(*ty)).collect()
    }

    /// The signature of the code of a function value
    pub fn sig(&mut self, params: &[Ty], result: Ty) -> u32 {
        let params = [tanda_ir::Type::Ptr].into_iter().chain(self.all_regs(params)).collect();
        let results = self.regs(result);
        self.module.sig(Sig { params, results, fails: true })
    }

    fn new_func(&mut self) -> u32 {
        self.module.funcs.push(Func::default());
        self.module.funcs.len() as u32 - 1
    }

    /// The function of the module for a function of the program
    pub fn func(&mut self, i: u32) -> u32 {
        if let Some(index) = self.funcs[i as usize] {
            return index;
        }
        let index = self.new_func();
        self.funcs[i as usize] = Some(index);
        self.queue.push(Job::Func(index, &self.hir.funcs[i as usize]));
        index
    }
    /// The types of its parameters and of its result
    pub fn types_of(&mut self, i: u32) -> (Vec<Ty>, Ty) {
        let f = &self.hir.funcs[i as usize];
        (f.types.iter().map(|ty| self.tables.types.add(ty)).collect(), self.tables.types.add(&f.result))
    }

    /// The object of a function of the program that is used as a value. It captures nothing, so there is only one.
    pub fn func_value(&mut self, i: u32) -> u32 {
        if let Some(data) = self.values[i as usize] {
            return data;
        }
        let target = self.func(i);
        let (params, result) = self.types_of(i);
        let regs: Vec<_> = [tanda_ir::Type::Ptr].into_iter().chain(self.all_regs(&params)).collect();
        let index = self.new_func();
        let mut s = Ssa::new(&clean(index, "value"), &regs, &self.regs(result));
        let args = s.params(0)[1..].to_vec();
        let mut outs = self.regs(result);
        outs.push(tanda_ir::Type::Bool);
        let out = s.b.emit(Op::Call(target, args), &outs);
        let (bad, good) = (s.cold(), s.block(&[]));
        s.branch(out + outs.len() as u32 - 1, bad, good);
        s.enter(bad);
        s.stop(End::Fail);
        s.enter(good);
        s.stop(End::Return((out..out + outs.len() as u32 - 1).collect()));
        self.module.funcs[index as usize] = s.finish(&self.module.runtime);
        let nothing = self.tables.types.add_fields(&[]);
        let items = [tanda_ir::object::FOREVER, 0, 0, nothing as i64].map(Item::I64);
        let data = self.data(items.into_iter().chain([Item::Code(index)]).collect());
        self.values[i as usize] = Some(data);
        data
    }

    /// The code of a lambda, which is written later
    pub fn lambda_code(&mut self, lambda: &'e Lambda, params: Vec<Ty>, captured: Ty, result: Ty) -> u32 {
        let index = self.new_func();
        self.queue.push(Job::Lambda { index, lambda, params, captured, result });
        index
    }

    fn door(&mut self, what: What, target: u32, f: &hir::Func) -> Entry {
        let (args, result) = (self.tables.types.add_fields(&f.types), self.tables.types.add(&f.result));
        let index = self.new_func();
        let s = Ssa::new(&clean(index, "door"), &[tanda_ir::Type::Ptr; 2], &[]);
        let mut fun = Fun::new(self, s, 0, Live::default(), result);
        let ends = fun.s.params(0);
        let parts = fun.get(ends[0], 0, args);
        fun.retain(args, &parts);
        let out = fun.invoke(target, parts, result);
        fun.put(ends[1], 0, result, &out);
        fun.s.stop(End::Return(vec![]));
        let s = fun.s;
        self.module.funcs[index as usize] = s.finish(&self.module.runtime);
        self.module.doors.push(index);
        Entry { what, door: self.module.doors.len() as u32 - 1, args, result }
    }

    fn function(&mut self, index: u32, f: &'e hir::Func) {
        let params: Vec<Ty> = f.types.iter().map(|ty| self.tables.types.add(ty)).collect();
        let result = self.tables.types.add(&f.result);
        let s = Ssa::new(&clean(index, &f.name), &self.all_regs(&params), &self.regs(result));
        let mut fun = Fun::new(self, s, f.slots, Live::of_func(f), result);
        let mut regs = fun.s.params(0).into_iter();
        for (slot, ty) in params.iter().enumerate() {
            let count = fun.parts_of(*ty).len();
            let parts: Vec<Val> = regs.by_ref().take(count).collect();
            fun.scope.vars[slot] = fun.owner(*ty, &parts);
        }
        fun.contracts(&f.requires, "R006", "requires", &f.name);
        if f.ensures.is_empty() {
            let parts = fun.own_as(&f.body, result);
            fun.leave(parts);
        } else {
            let (block, vars, height) = (fun.s.block(&[]), fun.result_vars(result), fun.mark());
            fun.scope.exit = Exit::Jump { block, result: vars.clone(), height };
            let parts = fun.own_as(&f.body, result);
            fun.leave(parts);
            fun.s.enter(block);
            let parts = fun.read_all(&vars);
            let var = fun.owner(result, &parts);
            fun.scope.vars[f.result_slot as usize] = var;
            fun.contracts(&f.ensures, "R007", "ensures", &f.name);
            let parts = fun.take(var, 0, vars.len());
            fun.scope.exit = Exit::Leave;
            fun.leave(parts);
        }
        let s = fun.s;
        self.module.funcs[index as usize] = s.finish(&self.module.runtime);
    }

    fn lambda(&mut self, index: u32, lambda: &'e Lambda, params: &[Ty], captured: Ty, result: Ty) {
        let regs: Vec<_> = [tanda_ir::Type::Ptr].into_iter().chain(self.all_regs(params)).collect();
        let s = Ssa::new(&clean(index, "lambda"), &regs, &self.regs(result));
        let mut fun = Fun::new(self, s, lambda.slots, Live::of_lambda(lambda), result);
        let mut regs = fun.s.params(0).into_iter();
        let object = regs.next().unwrap_or(0);
        for (slot, ty) in params.iter().enumerate() {
            let count = fun.parts_of(*ty).len();
            let parts: Vec<Val> = regs.by_ref().take(count).collect();
            fun.scope.vars[slot] = fun.owner(*ty, &parts);
        }
        // The object stays alive for the whole call, so what is in it needs no owner here.
        if let Kind::Fields(fields) = fun.kind(captured) {
            for (i, field) in fields.iter().enumerate() {
                let parts = fun.get(object, objects::CAPTURED + field.at as i32, field.ty);
                let slot = params.len() + i;
                fun.scope.vars[slot] = if fun.scope.live.changed[slot] {
                    fun.retain(field.ty, &parts);
                    fun.owner(field.ty, &parts)
                } else {
                    fun.new_var(field.ty, &parts, false)
                };
            }
        }
        let parts = fun.own_as(&lambda.body, result);
        fun.leave(parts);
        let s = fun.s;
        self.module.funcs[index as usize] = s.finish(&self.module.runtime);
    }

    /// `(box) -> box`: the same value in a box with one owner, a copy when it is shared. It takes the box unless it fails.
    pub fn own_box(&mut self, ty: Ty, inner: Ty) -> u32 {
        if let Some(index) = self.own_box.get(&ty) {
            return *index;
        }
        let index = self.new_func();
        self.own_box.insert(ty, index);
        let s = Ssa::new(&clean(index, "own_box"), &[tanda_ir::Type::Ptr], &[tanda_ir::Type::Ptr]);
        let mut fun = Fun::new(self, s, 0, Live::default(), ty);
        let old = fun.s.params(0)[0];
        let (alone, shared) = (fun.s.block(&[]), fun.s.block(&[]));
        let unique = fun.s.op(Op::Unique(old));
        fun.s.branch(unique, alone, shared);
        fun.s.enter(alone);
        fun.s.stop(End::Return(vec![old]));
        fun.s.enter(shared);
        let size = fun.s.int(fun.size(inner) as i64);
        let (new, failed) = fun.rt("new", &[size]);
        fun.leave_if(failed, None);
        let parts = fun.get(old, tanda_ir::object::BODY, inner);
        fun.retain(inner, &parts);
        fun.put(new, tanda_ir::object::BODY, inner, &parts);
        fun.release(ty, &[old]);
        fun.s.stop(End::Return(vec![new]));
        let s = fun.s;
        self.module.funcs[index as usize] = s.finish(&self.module.runtime);
        index
    }
}

impl<'e> Fun<'_, 'e> {
    /// Calls a function of this module, whose errors have their place already. It takes the arguments.
    pub fn invoke(&mut self, target: u32, args: Vec<Val>, result: Ty) -> Vec<Val> {
        let mut outs = self.up.regs(result);
        outs.push(tanda_ir::Type::Bool);
        let out = self.s.b.emit(Op::Call(target, args), &outs);
        self.leave_if(out + outs.len() as u32 - 1, None);
        (out..out + outs.len() as u32 - 1).collect()
    }

    /// The steps, and one call deeper. After that the arguments, which are held from `mark` on, belong to the function.
    fn before(&mut self, steps: i64, mark: usize, span: Span) {
        self.steps(steps, span);
        let deep = self.s.op(Op::Enter);
        self.seldom(deep, |me| me.raise("fail_deep", &[], span));
        self.forget(mark);
    }

    /// Calls a function of the program. The arguments are held from `mark` on.
    pub fn call_func(&mut self, i: u32, args: Vec<Val>, mark: usize, span: Span) -> V {
        let (target, (_, result)) = (self.up.func(i), self.up.types_of(i));
        self.before(1, mark, span);
        let mut outs = self.up.regs(result);
        outs.push(tanda_ir::Type::Bool);
        let out = self.s.b.emit(Op::Call(target, args), &outs);
        self.after(out, outs.len(), result)
    }
    /// Calls a function value, which stays with its owner. The type of its code is `params -> result`.
    pub fn call_value(&mut self, f: &V, (params, result): (&[Ty], Ty), args: Vec<Val>, steps: i64, mark: usize, span: Span) -> V {
        self.before(steps, mark, span);
        let object = self.one(f);
        let code = self.s.load(Mem::Ptr, object, objects::CODE);
        let sig = self.up.sig(params, result);
        let mut outs = self.up.regs(result);
        outs.push(tanda_ir::Type::Bool);
        let args = [object].into_iter().chain(args).collect();
        let out = self.s.b.emit(Op::CallIndirect(code, sig, args), &outs);
        self.after(out, outs.len(), result)
    }
    fn after(&mut self, out: Val, outs: usize, result: Ty) -> V {
        self.s.op(Op::Leave);
        let failed = out + outs as u32 - 1;
        self.leave_if(failed, None);
        V { ty: result, parts: (out..failed).collect(), temp: true }
    }

    /// Leaves the function, or what stands for one, with this result, which it owns.
    pub fn leave(&mut self, parts: Vec<Val>) {
        match self.scope.exit.clone() {
            Exit::Leave => {
                self.clear(0);
                self.s.stop(End::Return(parts));
            }
            Exit::Jump { block, result, height } => {
                self.write_all(&result, &parts);
                self.clear(height);
                self.s.jump(block, &[]);
                let next = self.s.block(&[]);
                self.s.enter(next);
            }
        }
    }

    fn contracts(&mut self, conditions: &'e [Expr], code: &'static str, word: &str, name: &str) {
        for (i, e) in conditions.iter().enumerate() {
            let which = if conditions.len() > 1 { format!("{word} {}", i + 1) } else { word.to_string() };
            self.check(e, None, code, format!("{which} of {name} does not hold"));
        }
    }

    /// A lambda as a value: an object with its code and copies of what it captures
    pub fn closure(&mut self, lambda: &'e Lambda, ty: &Type, span: Span) -> V {
        let Type::Fn(params, result) = ty else {
            self.up.refuse("a lambda without its type", span);
            return self.unit();
        };
        let params: Vec<Ty> = params.iter().map(|ty| self.ty(ty)).collect();
        let result = self.ty(result);
        let mut types = vec![];
        for slot in &lambda.captures {
            let var = self.var(*slot);
            debug_assert!(var != NO_VAR);
            types.push(self.up.tables.types.get(self.vars[var as usize].ty).ty.clone());
        }
        let captured = self.up.tables.types.add_fields(&types);
        let code = self.up.lambda_code(lambda, params, captured, result);
        let size = self.s.int(8 + self.size(captured) as i64);
        let object = self.call("new", &[size], span);
        let (code, info) = (self.s.op(Op::Code(code)), self.number(captured));
        self.s.store(Mem::Ptr, object, objects::CODE, code);
        self.s.store(Mem::I64, object, INFO, info);
        let Kind::Fields(fields) = self.kind(captured) else { return self.unit() };
        for (field, slot) in fields.iter().zip(&lambda.captures) {
            let parts = self.read(self.var(*slot));
            self.retain(field.ty, &parts);
            self.put(object, objects::CAPTURED + field.at as i32, field.ty, &parts);
        }
        let ty = self.ty(ty);
        self.object(ty, object)
    }

    /// Writes down what the runtime has to know to call a builtin.
    pub fn table_call(&mut self, id: u16, types: &[Type], args: Ty, place: Option<Ty>, result: Ty) -> Val {
        self.up.tables.calls.push(tanda_rt::Call { id, types: types.to_vec(), args, place, result });
        self.s.int(self.up.tables.calls.len() as i64 - 1)
    }
    pub fn table_check(&mut self, code: &'static str, text: String, sides: Option<Ty>) -> Val {
        self.up.tables.checks.push(Check { code, text, sides });
        self.s.int(self.up.tables.checks.len() as i64 - 1)
    }
}
