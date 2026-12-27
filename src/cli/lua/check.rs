//! The option `plays do --check`, which finds mistakes in a script without
//! running it.
//!
//! It does not connect to Plays. The crate `full_moon` parses the script as
//! Lua 5.4. The check then compares the script with the commands and events in
//! this program:
//!
//! - Each name under `plays`, and under a handle in a local variable such as
//!   `local b = plays.block(…)`, must exist.
//! - The arguments of a command are checked if they are written as a table.
//!   Each one must be known, none can be missing, and literal values must be
//!   valid.
//! - The types for `plays.wait`, `plays.on` and the method `wait` of a handle
//!   must be events or cues.
//!
//! The check reports only what it can see in the code. It ignores a table that
//! is built elsewhere and a name that it cannot follow.

use std::fmt;

use full_moon::LuaVersion;
use full_moon::ast::{Assignment, Block, FunctionBody, Index, Var};
use full_moon::ast::{
    Call, Expression, Field, FunctionArgs, FunctionCall, GenericFor, LocalAssignment,
    LocalFunction, NumericFor, Parameter, Prefix, Suffix, TableConstructor, UnOp, VarExpression,
};
use full_moon::node::Node;
use full_moon::tokenizer::{Position, TokenReference, TokenType};
use full_moon::visitors::Visitor;
use serde_json::{Map, Value};

use super::handles::Kind as Held;
use crate::api::events::{cues, kinds};
use crate::api::{self, Scope, Spec};

/// What `plays` has besides commands, and what each has under it.
const OWN: [(&str, &[&str]); 16] = [
    ("args", &[]),
    ("window_id", &[]),
    ("block_id", &[]),
    ("null", &[]),
    ("call", &[]),
    ("sleep", &[]),
    ("wait", &[]),
    ("mark", &[]),
    ("on", &[]),
    ("on_stop", &[]),
    ("after", &[]),
    ("every", &[]),
    ("stop", &[]),
    ("log", &[]),
    ("ls", &[]),
    ("json", &["encode", "decode"]),
];

/// A mistake in a script. The line and the column count from 1.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Problem {
    pub line: usize,
    pub column: usize,
    pub what: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.column, self.what)
    }
}

/// Returns the mistakes in `code`, in the order of their position.
///
/// If the code is not valid Lua, the result has only the syntax errors.
pub fn check(code: &str) -> Vec<Problem> {
    let parsed = full_moon::parse_fallible(code, LuaVersion::lua54());
    let mut problems: Vec<Problem> = parsed
        .errors()
        .iter()
        .map(|error| {
            let (start, _) = error.range();
            problem(start, error.error_message().into_owned())
        })
        .collect();
    if problems.is_empty() {
        let mut checker = Checker::default();
        checker.visit_ast(parsed.ast());
        problems = checker.problems;
    }
    problems.sort();
    problems.dedup();
    problems
}

fn problem(at: Position, what: String) -> Problem {
    Problem {
        line: at.line(),
        column: at.character(),
        what,
    }
}

/// What a local name holds, as far as it can be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holds {
    Handle(Held),
    /// Anything else: a `plays` of the script's own, say.
    Other,
}

/// Where a chain of names starts: `plays`, or a handle.
#[derive(Clone, Copy)]
enum Root {
    Plays,
    Handle(Held),
}

#[derive(Default)]
struct Checker {
    /// The names declared in each scope, innermost last.
    scopes: Vec<Vec<(String, Holds)>>,
    problems: Vec<Problem>,
}

impl Checker {
    fn say(&mut self, at: Option<Position>, what: String) {
        if let Some(at) = at {
            self.problems.push(problem(at, what));
        }
    }

    /// What the name `name` holds here, if it's a local's.
    fn holds(&self, name: &str) -> Option<Holds> {
        self.scopes
            .iter()
            .rev()
            .flat_map(|scope| scope.iter().rev())
            .find(|(found, _)| found == name)
            .map(|&(_, holds)| holds)
    }

    /// Declare `name` in the innermost scope.
    fn declare(&mut self, name: String, holds: Holds) {
        if self.scopes.is_empty() {
            self.scopes.push(Vec::new());
        }
        self.scopes.last_mut().expect("a scope").push((name, holds));
    }

    /// Give `name` a new value: a local's, where it's declared, else a
    /// global's, kept with the outermost scope's.
    fn assign(&mut self, name: &str, holds: Holds) {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(found) = scope.iter_mut().rev().find(|(found, _)| found == name) {
                found.1 = holds;
                return;
            }
        }
        if let Some(outermost) = self.scopes.first_mut() {
            outermost.push((name.to_owned(), holds));
        }
    }

    /// What `expression` holds, as far as it can be told: a handle, from
    /// `plays.block(…)`, `plays.window(…)` or either in `assert(…)`.
    fn held(&self, expression: Option<&Expression>) -> Holds {
        let Some(Expression::FunctionCall(call)) = expression else {
            return Holds::Other;
        };
        let suffixes: Vec<&Suffix> = call.suffixes().collect();
        match (call.prefix(), &suffixes[..]) {
            (Prefix::Name(name), [Suffix::Call(Call::AnonymousCall(args))])
                if name.token().to_string() == "assert" && self.holds("assert").is_none() =>
            {
                match &**args {
                    FunctionArgs::Parentheses { arguments, .. } => {
                        self.held(arguments.iter().next())
                    }
                    _ => Holds::Other,
                }
            }
            (
                Prefix::Name(name),
                [
                    Suffix::Index(Index::Dot { name: what, .. }),
                    Suffix::Call(_),
                ],
            ) if name.token().to_string() == "plays" && self.holds("plays").is_none() => {
                match what.token().to_string().as_str() {
                    "block" => Holds::Handle(Held::Block),
                    "window" => Holds::Handle(Held::Window),
                    _ => Holds::Other,
                }
            }
            _ => Holds::Other,
        }
    }

    /// A chain of names, `prefix` then `suffixes`, as `plays.a.b(…).c`.
    fn chain<'a>(&mut self, prefix: &Prefix, suffixes: impl Iterator<Item = &'a Suffix>) {
        let Prefix::Name(name) = prefix else {
            return;
        };
        let root = match (
            name.token().to_string().as_str(),
            self.holds(&name.token().to_string()),
        ) {
            ("plays", None) => Root::Plays,
            (_, Some(Holds::Handle(held))) => Root::Handle(held),
            _ => return,
        };
        let mut path: Vec<&TokenReference> = Vec::new();
        let mut next = None;
        for suffix in suffixes {
            match suffix {
                Suffix::Index(Index::Dot { name, .. }) => path.push(name),
                other => {
                    next = Some(other);
                    break;
                }
            }
        }
        let names: Vec<String> = path.iter().map(|name| name.token().to_string()).collect();
        match root {
            Root::Plays => self.plays(&path, &names, next),
            Root::Handle(held) => self.handle(held, &path, &names, next),
        }
    }

    /// `plays.<names>`, then `next`.
    fn plays(&mut self, path: &[&TokenReference], names: &[String], next: Option<&Suffix>) {
        let Some(first) = names.first() else {
            return;
        };
        if let Some(&(_, under)) = OWN.iter().find(|(own, _)| own == first) {
            if first == "args" {
                return;
            }
            if let Some(name) = names.get(1).filter(|name| !under.contains(&name.as_str())) {
                self.say(start(path[1]), format!("plays.{first} has no {name}"));
                return;
            }
            let args = call_args(next);
            match (first.as_str(), args) {
                ("wait" | "on", Some(args)) if names.len() == 1 => self.events(None, args),
                ("call", Some(args)) => self.call_by_id(args),
                _ => {}
            }
            return;
        }
        if first == "exec" {
            if let Some(name) = names.get(1).filter(|name| *name != "start") {
                self.say(start(path[1]), format!("plays.exec has no {name}"));
            }
            return;
        }
        let commands: Vec<(&'static str, &'static Spec)> =
            api::all().map(|spec| (spec.id, spec)).collect();
        let Some(id) = self.found(path, names, &commands, "Plays has no command") else {
            return;
        };
        let Some(args) = call_args(next) else {
            return;
        };
        match commands.iter().find(|(found, _)| *found == id) {
            Some(&(_, spec)) => {
                self.arguments(spec, Some(targets(spec.scope)), args, start(path[0]))
            }
            None if matches!(id.as_str(), "block" | "window") => {}
            None => self.say(
                start(path[0]),
                format!("{id} is commands' namespace, not one"),
            ),
        }
    }

    /// `b.<names>` of the handle `held`, then `next`.
    fn handle(
        &mut self,
        held: Held,
        path: &[&TokenReference],
        names: &[String],
        next: Option<&Suffix>,
    ) {
        let first = names.first().map(String::as_str);
        if first == Some("id") {
            return;
        }
        if first == Some("wait") || first.is_none() {
            let args = match next {
                Some(Suffix::Call(Call::MethodCall(method)))
                    if first.is_none() && method.name().token().to_string() == "wait" =>
                {
                    Some(method.args())
                }
                _ if first.is_some() => call_args(next),
                _ => None,
            };
            if let Some(args) = args {
                self.events(Some(held), args);
            }
            return;
        }
        let commands: Vec<(&'static str, &'static Spec)> = api::all()
            .filter(|spec| held.holds(spec.scope))
            .map(|spec| (held.path(spec.id), spec))
            .collect();
        let said = format!("a {}'s handle has no command", held.namespace());
        let Some(id) = self.found(path, names, &commands, &said) else {
            return;
        };
        let Some(args) = call_args(next) else {
            return;
        };
        match commands.iter().find(|(found, _)| *found == id) {
            Some(&(_, spec)) => self.arguments(spec, None, args, start(path[0])),
            None => self.say(
                start(path[0]),
                format!("{id} is commands' namespace, not one"),
            ),
        }
    }

    /// The command or namespace `names` name among `commands`, by their
    /// paths, saying `none` where the first that's neither is.
    fn found(
        &mut self,
        path: &[&TokenReference],
        names: &[String],
        commands: &[(&'static str, &'static Spec)],
        none: &str,
    ) -> Option<String> {
        let mut id = String::new();
        for (at, name) in names.iter().enumerate() {
            if !id.is_empty() {
                id.push('.');
            }
            id.push_str(name);
            let known = commands.iter().any(|(found, _)| {
                *found == id
                    || found
                        .strip_prefix(id.as_str())
                        .is_some_and(|rest| rest.starts_with('.'))
            });
            if !known {
                self.say(start(path[at]), format!("{none} {id}"));
                return None;
            }
        }
        Some(id)
    }

    /// `plays.call("id", args)`: the command, and its arguments.
    fn call_by_id(&mut self, args: &FunctionArgs) {
        let FunctionArgs::Parentheses { arguments, .. } = args else {
            return;
        };
        let mut given = arguments.iter();
        let Some(Expression::String(id)) = given.next() else {
            return;
        };
        let Some(id_text) = text(id) else {
            return;
        };
        let Some(spec) = api::find(&id_text) else {
            self.say(start(id), format!("Plays has no command {id_text}"));
            return;
        };
        match given.next() {
            None => self.given(spec, Some(targets(spec.scope)), None, start(id)),
            Some(Expression::TableConstructor(table)) => {
                self.given(spec, Some(targets(spec.scope)), Some(table), start(id));
            }
            Some(_) => {}
        }
    }

    /// The arguments `args` give the command `spec`, with what it acts on,
    /// `targets`, or none on a handle.
    fn arguments(
        &mut self,
        spec: &Spec,
        targets: Option<&[&str]>,
        args: &FunctionArgs,
        at: Option<Position>,
    ) {
        match args {
            FunctionArgs::TableConstructor(table) => self.given(spec, targets, Some(table), at),
            FunctionArgs::Parentheses { arguments, .. } => match arguments.iter().next() {
                None => self.given(spec, targets, None, at),
                Some(Expression::TableConstructor(table)) => {
                    self.given(spec, targets, Some(table), at)
                }
                Some(Expression::Symbol(nil)) if nil.token().to_string() == "nil" => {
                    self.given(spec, targets, None, at);
                }
                Some(Expression::String(_) | Expression::Number(_)) => {
                    let first = arguments.iter().next().and_then(Node::start_position);
                    self.say(
                        first,
                        format!("{}'s arguments are a table of them", spec.id),
                    );
                }
                Some(_) => {}
            },
            FunctionArgs::String(text) => {
                self.say(
                    start(text),
                    format!("{}'s arguments are a table of them", spec.id),
                );
            }
            _ => {}
        }
    }

    /// The table `table`, or none, given to `spec` as its arguments.
    fn given(
        &mut self,
        spec: &Spec,
        targets: Option<&[&str]>,
        table: Option<&TableConstructor>,
        at: Option<Position>,
    ) {
        let targets = targets.unwrap_or_default();
        let mut named: Vec<String> = Vec::new();
        let mut seen_all = true;
        for field in table.into_iter().flat_map(|table| table.fields().iter()) {
            let (name, key, value) = match field {
                Field::NameKey { key, value, .. } => {
                    (key.token().to_string(), key.start_position(), value)
                }
                Field::ExpressionKey { key, value, .. } => match &**key {
                    Expression::String(name) if text(name).is_some() => {
                        (text(name).unwrap_or_default(), name.start_position(), value)
                    }
                    _ => {
                        seen_all = false;
                        continue;
                    }
                },
                Field::NoKey(value) => {
                    let what = format!("{}'s arguments are named: KEY = value", spec.id);
                    self.say(value.start_position(), what);
                    seen_all = false;
                    continue;
                }
                _ => {
                    seen_all = false;
                    continue;
                }
            };
            let value = literal(value);
            if value == Some(Value::Null) {
                continue;
            }
            named.push(name.clone());
            if targets.contains(&name.as_str()) {
                continue;
            }
            let Some(arg) = spec.args.iter().find(|arg| arg.name == name) else {
                let mut takes: Vec<&str> = spec.args.iter().map(|arg| arg.name).collect();
                takes.extend(targets);
                let what = match takes[..] {
                    [] => format!("{} takes no {name}: it takes no arguments", spec.id),
                    _ => format!("{} takes no {name}: it takes {}", spec.id, takes.join(", ")),
                };
                self.say(key, what);
                continue;
            };
            if let Some(Err(why)) = value.map(|value| arg.check(&value)) {
                self.say(key, format!("{}: {why}", spec.id));
            }
        }
        if !seen_all {
            return;
        }
        for arg in spec.args.iter().filter(|arg| arg.required) {
            if !named.iter().any(|name| name == arg.name) {
                self.say(at, format!("{} needs {}", spec.id, arg.name));
            }
        }
    }

    /// The event types a wait or `plays.on` is given, as the handle
    /// `held` names them, if it's one's.
    fn events(&mut self, held: Option<Held>, args: &FunctionArgs) {
        let first = match args {
            FunctionArgs::Parentheses { arguments, .. } => arguments.iter().next(),
            FunctionArgs::String(name) => {
                self.event(held, name);
                return;
            }
            _ => None,
        };
        match first {
            Some(Expression::String(name)) => self.event(held, name),
            Some(Expression::TableConstructor(listed)) => {
                for field in listed.fields() {
                    if let Field::NoKey(Expression::String(name)) = field {
                        self.event(held, name);
                    }
                }
            }
            _ => {}
        }
    }

    /// The event type `name`, as the handle `held` names it if it's one's:
    /// an event's, or a cue.
    fn event(&mut self, held: Option<Held>, name: &TokenReference) {
        let Some(given) = text(name) else {
            return;
        };
        let kind = held.map_or_else(|| given.clone(), |held| held.event("1", &given));
        if cues::is_cue(&kind) {
            if let Err(why) = cues::parse(&kind) {
                self.say(start(name), why);
            }
        } else if !kinds::all().any(|(_, known)| known.name == kind) {
            self.say(start(name), format!("{given} is no event's type"));
        }
    }
}

impl Visitor for Checker {
    fn visit_block(&mut self, _: &Block) {
        self.scopes.push(Vec::new());
    }

    fn visit_block_end(&mut self, _: &Block) {
        self.scopes.pop();
    }

    fn visit_function_body(&mut self, body: &FunctionBody) {
        let names = body
            .parameters()
            .iter()
            .filter_map(|parameter| match parameter {
                Parameter::Name(name) => Some((name.token().to_string(), Holds::Other)),
                _ => None,
            });
        self.scopes.push(names.collect());
    }

    fn visit_function_body_end(&mut self, _: &FunctionBody) {
        self.scopes.pop();
    }

    fn visit_generic_for(&mut self, looped: &GenericFor) {
        let names = looped
            .names()
            .iter()
            .map(|name| (name.token().to_string(), Holds::Other));
        self.scopes.push(names.collect());
    }

    fn visit_generic_for_end(&mut self, _: &GenericFor) {
        self.scopes.pop();
    }

    fn visit_numeric_for(&mut self, looped: &NumericFor) {
        let name = looped.index_variable().token().to_string();
        self.scopes.push(vec![(name, Holds::Other)]);
    }

    fn visit_numeric_for_end(&mut self, _: &NumericFor) {
        self.scopes.pop();
    }

    fn visit_local_function(&mut self, function: &LocalFunction) {
        self.declare(function.name().token().to_string(), Holds::Other);
    }

    fn visit_local_assignment_end(&mut self, assignment: &LocalAssignment) {
        let values: Vec<&Expression> = assignment.expressions().iter().collect();
        for (at, name) in assignment.names().iter().enumerate() {
            let holds = self.held(values.get(at).copied());
            self.declare(name.token().to_string(), holds);
        }
    }

    fn visit_assignment_end(&mut self, assignment: &Assignment) {
        let values: Vec<&Expression> = assignment.expressions().iter().collect();
        for (at, var) in assignment.variables().iter().enumerate() {
            if let Var::Name(name) = var {
                let holds = self.held(values.get(at).copied());
                self.assign(&name.token().to_string(), holds);
            }
        }
    }

    fn visit_function_call(&mut self, call: &FunctionCall) {
        self.chain(call.prefix(), call.suffixes());
    }

    fn visit_var_expression(&mut self, var: &VarExpression) {
        self.chain(var.prefix(), var.suffixes());
    }
}

/// What a command acts on, named among its arguments: none for one on the
/// app, or every block.
fn targets(scope: Scope) -> &'static [&'static str] {
    match scope {
        Scope::Block => &["window_id", "block_id"],
        Scope::AnyWindow | Scope::Window | Scope::Blocks => &["window_id"],
        Scope::App | Scope::EveryBlock => &[],
    }
}

/// The arguments of `next`, if it calls what comes before it.
fn call_args(next: Option<&Suffix>) -> Option<&FunctionArgs> {
    match next {
        Some(Suffix::Call(Call::AnonymousCall(args))) => Some(args),
        _ => None,
    }
}

fn start(token: &TokenReference) -> Option<Position> {
    Some(token.token().start_position())
}

/// The text a string literal holds, if it has no escapes to read.
fn text(token: &TokenReference) -> Option<String> {
    match token.token().token_type() {
        TokenType::StringLiteral { literal, .. } if !literal.contains('\\') => {
            Some(literal.to_string())
        }
        _ => None,
    }
}

/// The value `expression` is, if it's written out: as JSON, as a call
/// would send it.
fn literal(expression: &Expression) -> Option<Value> {
    match expression {
        Expression::Number(number) => number_value(&number.token().to_string(), false),
        Expression::UnaryOperator {
            unop: UnOp::Minus(_),
            expression,
        } => match &**expression {
            Expression::Number(number) => number_value(&number.token().to_string(), true),
            _ => None,
        },
        Expression::String(string) => text(string).map(Value::String),
        Expression::Symbol(symbol) => match symbol.token().to_string().as_str() {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            "nil" => Some(Value::Null),
            _ => None,
        },
        Expression::Parentheses { expression, .. } => literal(expression),
        Expression::TableConstructor(table) => table_value(table),
        _ => None,
    }
}

/// A number written as `written`, negated if `negative`: an integer, as
/// Lua reads one, or a float.
fn number_value(written: &str, negative: bool) -> Option<Value> {
    let sign = if negative { -1 } else { 1 };
    if let Ok(integer) = written.parse::<i64>() {
        return Some(Value::from(sign * integer));
    }
    if let Some(hex) = written
        .strip_prefix("0x")
        .or_else(|| written.strip_prefix("0X"))
    {
        return i64::from_str_radix(hex, 16)
            .ok()
            .map(|integer| Value::from(sign * integer));
    }
    let float: f64 = written.parse().ok()?;
    serde_json::Number::from_f64(if negative { -float } else { float }).map(Value::Number)
}

/// A table written out, as JSON: a list of items, an object of named
/// fields, `{}` an empty object.
fn table_value(table: &TableConstructor) -> Option<Value> {
    let fields: Vec<&Field> = table.fields().iter().collect();
    if fields.is_empty() {
        return Some(Value::Object(Map::new()));
    }
    if fields.iter().all(|field| matches!(field, Field::NoKey(_))) {
        let items = fields.iter().map(|field| match field {
            Field::NoKey(value) => literal(value),
            _ => None,
        });
        return items.collect::<Option<Vec<Value>>>().map(Value::Array);
    }
    let mut object = Map::new();
    for field in fields {
        let Field::NameKey { key, value, .. } = field else {
            return None;
        };
        object.insert(key.token().to_string(), literal(value)?);
    }
    Some(Value::Object(object))
}

#[cfg(test)]
#[path = "tests/check.rs"]
mod tests;
