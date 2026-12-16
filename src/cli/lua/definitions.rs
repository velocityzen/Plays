//! `plays completions lua`: the definitions lua-language-server, and the
//! editors that use it, complete, describe and check a script's `plays`
//! with, a `---@meta` file written from the registry, so it has the
//! commands this program has. Each command a function, its arguments a
//! class, typed; what it hands back, as its reference sketches it, then
//! why not; `plays.block(name)` and `plays.window(name)` handing back
//! handles, with the commands that act on what they hold; each event's
//! type, and its payload a class, for `plays.wait`, `plays.on` and a
//! handle's `wait`. What doesn't change with the commands is in
//! `definitions.lua`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::handles::Kind as Held;
use crate::api::args::{Arg, Kind};
use crate::api::events::{EventKind, kinds};
use crate::api::{self, Scope, Spec};

/// `plays` and what doesn't change with the commands, with places for
/// what does.
const API: &str = include_str!("definitions.lua");

/// Lua's own words: a field named as one is quoted.
const KEYWORDS: [&str; 22] = [
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in",
    "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

/// The definitions, as `plays completions lua` prints them.
pub fn definitions() -> String {
    let commands: Vec<&'static Spec> = api::all().filter(|spec| !spec.developer).collect();
    let events: Vec<&'static EventKind> = kinds::all().map(|(_, kind)| kind).collect();
    let mut classes = String::new();
    let returns: BTreeMap<&str, String> = commands
        .iter()
        .map(|spec| (spec.id, returned(spec, &mut classes)))
        .collect();
    let entries: Vec<Entry> = commands
        .iter()
        .map(|&spec| Entry {
            path: spec.id,
            spec,
            args: args(spec, &mut classes),
            returns: &returns[spec.id],
        })
        .collect();
    let mut trees = String::new();
    let namespaces = tree(&mut trees, "plays", &entries, &|path| match path {
        "block" => handle_overload(Held::Block),
        "window" => handle_overload(Held::Window),
        _ => String::new(),
    });
    for held in Held::ALL {
        handle(&mut trees, held, &entries, &events);
    }
    let named: Vec<(String, String)> = events
        .iter()
        .map(|kind| (kind.name.to_owned(), payload(kind)))
        .collect();
    let mut text = API
        .replace("--{namespaces}\n", &namespaces)
        .replace("--{wait}\n", &wait_overloads(&named))
        .replace("--{on}\n", &on_overloads(&named));
    text.push('\n');
    text.push_str(&aliases(&commands, &events));
    text.push_str(&trees);
    text.push_str(&classes);
    for kind in &events {
        payload_class(&mut text, kind);
    }
    text
}

/// A command where a tree has it: under what path, the class of the
/// arguments it takes there, if any, and the type of what it hands back.
struct Entry<'a> {
    path: &'a str,
    spec: &'static Spec,
    args: Option<String>,
    returns: &'a str,
}

impl Entry<'_> {
    /// Whether it may be called with no arguments.
    fn args_optional(&self) -> bool {
        !self.spec.args.iter().any(|arg| arg.required)
    }

    /// Its parameters, as a function's type has them.
    fn params(&self) -> String {
        match &self.args {
            Some(class) if self.args_optional() => format!("args?: {class}"),
            Some(class) => format!("args: {class}"),
            None => String::new(),
        }
    }

    /// The command as a callable namespace's overload.
    fn overload(&self) -> String {
        format!(
            "---@overload fun({}): {}?, string?\n",
            self.params(),
            self.returns
        )
    }

    /// Its description, then its parameter and what it hands back.
    fn doc(&self, indent: &str) -> String {
        let spec = self.spec;
        let mut doc = format!(
            "{indent}---**{}**\n{indent}---\n{indent}---{}\n",
            spec.title,
            line(spec.description)
        );
        if let Some(class) = &self.args {
            let optional = if self.args_optional() { "?" } else { "" };
            writeln!(doc, "{indent}---@param args{optional} {class}").ok();
        }
        match spec.returns {
            Some(returns) => writeln!(
                doc,
                "{indent}---@return {}? result {}",
                self.returns,
                line(returns)
            ),
            None => writeln!(doc, "{indent}---@return true? ok"),
        }
        .ok();
        writeln!(doc, "{indent}---@return string? why Why not, if it failed.").ok();
        doc
    }
}

/// A namespace in a tree: the namespaces in it, the commands under it, and
/// the command it is too, if it is one.
#[derive(Default)]
struct Node<'a> {
    children: BTreeSet<&'a str>,
    commands: Vec<&'a Entry<'a>>,
    called: Option<&'a Entry<'a>>,
}

/// The namespaces of `entries`, by path, `""` the root's.
fn nodes<'a>(entries: &'a [Entry<'a>]) -> BTreeMap<String, Node<'a>> {
    let mut nodes: BTreeMap<String, Node> = BTreeMap::new();
    nodes.entry(String::new()).or_default();
    for entry in entries {
        let parts: Vec<&str> = entry.path.split('.').collect();
        for depth in 1..parts.len() {
            let parent = parts[..depth - 1].join(".");
            let node = nodes.entry(parent).or_default();
            node.children.insert(parts[depth - 1]);
            nodes.entry(parts[..depth].join(".")).or_default();
        }
    }
    for entry in entries {
        if let Some(node) = nodes.get_mut(entry.path) {
            node.called = Some(entry);
        } else {
            let parent = entry.path.rsplit_once('.').map_or("", |(parent, _)| parent);
            nodes
                .entry(parent.to_owned())
                .or_default()
                .commands
                .push(entry);
        }
    }
    nodes
}

/// The class of the namespace at `path` in the tree `root`.
fn class(root: &str, path: &str) -> String {
    if path.is_empty() {
        root.to_owned()
    } else {
        format!("{root}.{path}")
    }
}

/// The namespaces of the tree `root` has `entries` in, each a class with
/// its commands, written to `out` but the root's, whose fields, its
/// namespaces, it hands back. `extra` has what a namespace's class has
/// besides, by its path.
fn tree(out: &mut String, root: &str, entries: &[Entry], extra: &dyn Fn(&str) -> String) -> String {
    let nodes = nodes(entries);
    let fields = |path: &str, node: &Node| {
        let mut fields = String::new();
        for child in &node.children {
            let path = if path.is_empty() {
                (*child).to_owned()
            } else {
                format!("{path}.{child}")
            };
            writeln!(fields, "---@field {} {}", field(child), class(root, &path)).ok();
        }
        fields
    };
    for (path, node) in nodes.iter().filter(|(path, _)| !path.is_empty()) {
        let doc = node.called.map(|entry| entry.doc("")).unwrap_or_default();
        let doc: String = doc
            .lines()
            .filter(|line| !line.contains("---@"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut head = if doc.is_empty() {
            String::new()
        } else {
            doc + "\n"
        };
        writeln!(head, "---@class {}", class(root, path)).ok();
        head.push_str(&fields(path, node));
        if let Some(entry) = node.called {
            head.push_str(&entry.overload());
        }
        head.push_str(&extra(path));
        namespace(out, &head, &node.commands);
    }
    fields("", &nodes[""])
}

/// A namespace's class, `head`, and its `commands`, in a block of their
/// own.
fn namespace(out: &mut String, head: &str, commands: &[&Entry]) {
    out.push_str("do\n");
    for line in head.lines() {
        writeln!(out, "  {line}").ok();
    }
    out.push_str("  local node = {}\n");
    for entry in commands {
        let name = entry.path.rsplit('.').next().unwrap_or(entry.path);
        let param = if entry.args.is_some() { "args" } else { "" };
        writeln!(
            out,
            "\n{}  function node.{name}({param}) end",
            entry.doc("  ")
        )
        .ok();
    }
    out.push_str("end\n\n");
}

/// The overload of `plays.block` or `plays.window` that holds one.
fn handle_overload(held: Held) -> String {
    let name = match held {
        Held::Block => "plays.BlockName",
        Held::Window => "plays.WindowName",
    };
    format!(
        "---@overload fun(name?: {name}): {}?, string?\n",
        handle_class(held)
    )
}

/// The class of a handle.
fn handle_class(held: Held) -> &'static str {
    match held {
        Held::Block => "plays.Block",
        Held::Window => "plays.Window",
    }
}

/// The handle `held`: the commands that act on what it holds, under its
/// class, its id and its wait, for its events by the names it gives them.
fn handle(out: &mut String, held: Held, entries: &[Entry], events: &[&EventKind]) {
    let root = handle_class(held);
    let prefix = format!("{}.", held.namespace());
    let entries: Vec<Entry> = entries
        .iter()
        .filter(|entry| held.holds(entry.spec.scope))
        .map(|entry| Entry {
            path: held.path(entry.spec.id),
            spec: entry.spec,
            args: held_args(entry.spec, held),
            returns: entry.returns,
        })
        .collect();
    let namespaces = tree(out, root, &entries, &|_| String::new());
    let nodes = nodes(&entries);
    let what = match held {
        Held::Block => "A block, held by its id, as `plays.block(name)` hands it back.",
        Held::Window => "A window, held by its id, as `plays.window(name)` hands it back.",
    };
    let mut head = format!("---{what}\n---@class {root}\n---@field id string Its id.\n");
    head.push_str(&namespaces);
    let named: Vec<(String, String)> = events
        .iter()
        .filter_map(|kind| {
            let name = kind.name.strip_prefix(&prefix)?;
            Some((name.to_owned(), payload(kind)))
        })
        .collect();
    let alias = format!("{root}.EventType");
    let mut wait = format!(
        "---As `plays.wait`, for its events alone: by their names, as its commands are named, or in full.\n\
         ---@param event {alias}|{alias}[]\n\
         ---@param filter? plays.Filter\n\
         ---@param timeout? number Seconds, then nil and \"timeout\"; none waits on.\n\
         ---@param mark? integer `plays.mark()`'s, to hear from.\n\
         ---@return table? event Its payload; nil if none came.\n\
         ---@return string? why_or_type Why none came; with a list, the type that came.\n"
    );
    wait.push_str(&wait_overloads(&named));
    out.push_str("do\n");
    for line in head.lines() {
        writeln!(out, "  {line}").ok();
    }
    out.push_str("  local node = {}\n\n");
    for line in wait.lines() {
        writeln!(out, "  {line}").ok();
    }
    out.push_str("  function node.wait(event, filter, timeout, mark) end\n");
    for entry in &nodes[""].commands {
        let param = if entry.args.is_some() { "args" } else { "" };
        writeln!(
            out,
            "\n{}  function node.{}({param}) end",
            entry.doc("  "),
            entry.path
        )
        .ok();
    }
    out.push_str("end\n\n");
    writeln!(out, "---@alias {alias}").ok();
    for (name, _) in &named {
        writeln!(out, "---| \"{name}\"").ok();
    }
    out.push_str("---| plays.EventType\n\n");
}

/// The overloads of a wait for each of the events `named`, by the names
/// it's given them as, each handing back its payload's class.
fn wait_overloads(named: &[(String, String)]) -> String {
    let mut text = String::new();
    for (name, class) in named {
        writeln!(
            text,
            "---@overload fun(event: \"{name}\", filter?: plays.Filter, timeout?: number, \
             mark?: integer): {class}?, string?"
        )
        .ok();
    }
    text
}

/// The overloads of `plays.on` for each of the events `named`, each
/// handler given its payload's class.
fn on_overloads(named: &[(String, String)]) -> String {
    let mut text = String::new();
    for (name, class) in named {
        writeln!(
            text,
            "---@overload fun(event: \"{name}\", handler: fun(ctx: plays.Context, event: {class}))"
        )
        .ok();
    }
    text
}

/// Every command's id and every event's type, for `plays.call` and the
/// waits to offer.
fn aliases(commands: &[&Spec], events: &[&EventKind]) -> String {
    let mut text = String::from("---@alias plays.CommandId\n");
    for spec in commands {
        writeln!(text, "---| \"{}\" # {}", spec.id, line(spec.title)).ok();
    }
    text.push_str("\n---@alias plays.EventType\n");
    for kind in events {
        writeln!(text, "---| \"{}\" # {}", kind.name, line(kind.description)).ok();
    }
    text.push_str(
        "---| string # A cue: `block.<block>.position@120.5s`, `…@345f`, `…@end`, `…@-5s`, \
         `…@-120f`, `…@+10s` or `…@+300f`.\n\n",
    );
    text
}

/// The class of `kind`'s payload.
fn payload(kind: &EventKind) -> String {
    format!("plays.Event.{}", kind.name)
}

/// `kind`'s payload, a class: the ids of what it's about, then its fields.
fn payload_class(out: &mut String, kind: &EventKind) {
    writeln!(
        out,
        "---{}\n---@class {}",
        line(kind.description),
        payload(kind)
    )
    .ok();
    for id in kind.heard.ids() {
        let what = match *id {
            "window_id" => "Its window's id.",
            "window_title" => "Its window's title, as its title bar shows it.",
            "block_id" => "Its block's id.",
            _ => "Its block's title, as its header shows it.",
        };
        writeln!(out, "---@field {id} string {what}").ok();
    }
    for found in kind.fields {
        let optional = if found.optional { "?" } else { "" };
        let name = field(found.name);
        writeln!(
            out,
            "---@field {name}{optional} any {}",
            line(found.description)
        )
        .ok();
    }
    out.push('\n');
}

/// The class of the arguments `spec` takes as `plays` has it, with what
/// it acts on, if it takes any; its own written to `classes`.
fn args(spec: &Spec, classes: &mut String) -> Option<String> {
    let on = match spec.scope {
        Scope::Block => Some("plays.OnBlock"),
        Scope::AnyWindow | Scope::Window | Scope::Blocks => Some("plays.OnWindow"),
        Scope::App | Scope::EveryBlock => None,
    };
    let held = Held::ALL.into_iter().find(|held| held.holds(spec.scope));
    if spec.args.is_empty() {
        return on.map(str::to_owned);
    }
    let own = held.map_or_else(|| format!("plays.{}.Args", spec.id), |held| own(spec, held));
    writeln!(classes, "---@class {own}").ok();
    for arg in spec.args {
        argument(classes, arg);
    }
    classes.push('\n');
    let Some(on) = on else {
        return Some(own);
    };
    let class = format!("plays.{}.Args", spec.id);
    writeln!(classes, "---@class {class}: {own}, {on}\n").ok();
    Some(class)
}

/// The class of the arguments `spec` takes on the handle `held`, if it
/// takes any but what it acts on.
fn held_args(spec: &Spec, held: Held) -> Option<String> {
    (!spec.args.is_empty()).then(|| own(spec, held))
}

/// The class of `spec`'s own arguments, as `held`'s handle has it.
fn own(spec: &Spec, held: Held) -> String {
    format!("{}.{}.Args", handle_class(held), held.path(spec.id))
}

/// `arg`, a field of its command's class of arguments.
fn argument(out: &mut String, arg: &Arg) {
    let optional = if arg.required { "" } else { "?" };
    let (kind, range) = match &arg.kind {
        Kind::Integer { min } => ("integer".to_owned(), format!(" At least {min}.")),
        Kind::Number {
            min,
            max: Some(max),
        } => ("number".to_owned(), format!(" From {min} to {max}.")),
        Kind::Number { min, max: None } => ("number".to_owned(), format!(" At least {min}.")),
        Kind::Text => ("string".to_owned(), String::new()),
        Kind::Texts => ("string[]".to_owned(), String::new()),
        Kind::Integers { min } => ("integer[]".to_owned(), format!(" Each at least {min}.")),
        Kind::Toggle => ("boolean".to_owned(), String::new()),
        Kind::Choice(choices) => (words(&choices()), String::new()),
        Kind::Choices(choices) => (format!("({})[]", words(&choices())), String::new()),
        Kind::Any => ("any".to_owned(), String::new()),
    };
    let path = if arg.path {
        " From where the script runs, or from `~`."
    } else {
        ""
    };
    let name = field(arg.name);
    let description = line(arg.description);
    writeln!(
        out,
        "---@field {name}{optional} {kind} {description}{range}{path}"
    )
    .ok();
}

/// `choices`, a type of their words; text if there are none.
fn words(choices: &[&str]) -> String {
    if choices.is_empty() {
        return "string".to_owned();
    }
    let quoted: Vec<String> = choices.iter().map(|word| format!("\"{word}\"")).collect();
    quoted.join("|")
}

/// The type of what `spec` hands back: `true` for nothing; as its
/// reference sketches it, its classes written to `classes`; else any.
fn returned(spec: &Spec, classes: &mut String) -> String {
    let Some(returns) = spec.returns else {
        return "true".to_owned();
    };
    let Some(shape) = sketch(returns) else {
        return "any".to_owned();
    };
    let mut sketched = Sketched {
        classes,
        missing: Vec::new(),
    };
    sketched.render(&shape, &result_class(spec.id, &shape), None)
}

/// The class of what the command `id` hands back, `shape`: of each item,
/// for a list.
fn result_class(id: &str, shape: &Shape) -> String {
    match shape {
        Shape::List(_) => format!("plays.{id}.Item"),
        _ => format!("plays.{id}.Result"),
    }
}

/// What a command hands back, as its reference sketches it before saying
/// what it is: `{a, b: {c}}` an object, `[{a}]` a list, `[…]` as the field
/// before, `as block.ls` an item of what that command hands back, `or
/// null` if there may be none.
#[derive(Clone, Debug, PartialEq)]
enum Shape {
    /// A value, unsketched.
    Value,
    Null,
    Object {
        /// The command whose items it has the fields of, and more.
        like: Option<String>,
        fields: Vec<(String, Shape)>,
    },
    List(Box<Shape>),
    /// An item of what the command hands back.
    As(String),
    /// As the field before.
    Same,
    Or(Vec<Shape>),
}

/// What `returns` sketches, if it starts with one.
fn sketch(returns: &str) -> Option<Shape> {
    if !returns.starts_with(['{', '[']) {
        return None;
    }
    value(&mut Tokens(returns))
}

/// The words and marks of a sketch, in turn.
struct Tokens<'a>(&'a str);

impl<'a> Tokens<'a> {
    fn peek(&self) -> Option<&'a str> {
        let rest = self.0.trim_start();
        let first = rest.chars().next()?;
        let len = if "{}[],:…".contains(first) {
            first.len_utf8()
        } else {
            rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
                .unwrap_or(rest.len())
        };
        (len > 0).then(|| &rest[..len])
    }

    fn next(&mut self) -> Option<&'a str> {
        let token = self.peek()?;
        let rest = self.0.trim_start();
        self.0 = &rest[token.len()..];
        Some(token)
    }
}

/// Whether `token` is a name.
fn is_name(token: &str) -> bool {
    token.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
}

/// A value, or several, `or` between them.
fn value(tokens: &mut Tokens) -> Option<Shape> {
    let mut alternatives = vec![alternative(tokens)?];
    while tokens.peek() == Some("or") {
        tokens.next();
        alternatives.push(alternative(tokens)?);
    }
    Some(if alternatives.len() == 1 {
        alternatives.remove(0)
    } else {
        Shape::Or(alternatives)
    })
}

/// One value.
fn alternative(tokens: &mut Tokens) -> Option<Shape> {
    match tokens.next()? {
        "{" => object(tokens),
        "[" if tokens.peek() == Some("…") => {
            tokens.next();
            (tokens.next()? == "]").then_some(Shape::Same)
        }
        "[" => {
            let item = value(tokens)?;
            (tokens.next()? == "]").then(|| Shape::List(Box::new(item)))
        }
        "as" => Some(Shape::As(
            tokens.next().filter(|id| is_name(id))?.to_owned(),
        )),
        "null" => Some(Shape::Null),
        name if is_name(name) => Some(Shape::Value),
        _ => None,
    }
}

/// An object's fields, its `{` read.
fn object(tokens: &mut Tokens) -> Option<Shape> {
    let (mut like, mut fields) = (None, Vec::new());
    loop {
        match tokens.next()? {
            "as" => like = Some(tokens.next().filter(|id| is_name(id))?.to_owned()),
            name if is_name(name) => {
                let shape = if tokens.peek() == Some(":") {
                    tokens.next();
                    value(tokens)?
                } else {
                    Shape::Value
                };
                fields.push((name.to_owned(), shape));
            }
            _ => return None,
        }
        match tokens.next()? {
            "," => {}
            "}" => return Some(Shape::Object { like, fields }),
            _ => return None,
        }
    }
}

/// Sketches written as types, their objects' classes to `classes`; the
/// commands named by `as` whose items aren't objects, `missing`.
struct Sketched<'a> {
    classes: &'a mut String,
    missing: Vec<String>,
}

impl Sketched<'_> {
    /// `shape`'s type: an object's class named `name`. `before` is the type
    /// of the field before, for `[…]`.
    fn render(&mut self, shape: &Shape, name: &str, before: Option<&str>) -> String {
        match shape {
            Shape::Value => "any".to_owned(),
            Shape::Null => "nil".to_owned(),
            Shape::Same => before.unwrap_or("any").to_owned(),
            Shape::As(id) => self.item(id),
            Shape::List(item) => {
                let item = self.render(item, name, None);
                if item.contains('|') {
                    format!("({item})[]")
                } else {
                    format!("{item}[]")
                }
            }
            Shape::Object { like, fields } => self.object(name, like.as_deref(), fields),
            Shape::Or(alternatives) => {
                let some: Vec<&Shape> = alternatives
                    .iter()
                    .filter(|shape| **shape != Shape::Null)
                    .collect();
                if some.len() > 1
                    && some
                        .iter()
                        .all(|shape| matches!(shape, Shape::Object { .. }))
                {
                    return self.render(&merged(&some), name, before);
                }
                let kinds: Vec<String> = some
                    .iter()
                    .map(|shape| self.render(shape, name, before))
                    .collect();
                kinds.join("|")
            }
        }
    }

    /// An object's class, named `name`, with the fields of the items of
    /// the command `like` too.
    fn object(&mut self, name: &str, like: Option<&str>, fields: &[(String, Shape)]) -> String {
        let mut lines = String::new();
        let mut before: Option<String> = None;
        for (field_name, shape) in fields {
            let kind = self.render(shape, &format!("{name}.{field_name}"), before.as_deref());
            let optional =
                matches!(shape, Shape::Or(alternatives) if alternatives.contains(&Shape::Null));
            let optional = if optional { "?" } else { "" };
            writeln!(lines, "---@field {}{optional} {kind}", field(field_name)).ok();
            before = Some(kind);
        }
        let like = like
            .map(|id| format!(": {}", self.item(id)))
            .unwrap_or_default();
        writeln!(self.classes, "---@class {name}{like}\n{lines}").ok();
        name.to_owned()
    }

    /// The class of an item of what the command `id` hands back, or of
    /// all of it if it isn't a list.
    fn item(&mut self, id: &str) -> String {
        let shape = api::find(id).and_then(|spec| spec.returns).and_then(sketch);
        match shape {
            Some(Shape::List(item)) if matches!(*item, Shape::Object { .. }) => {
                format!("plays.{id}.Item")
            }
            Some(shape @ Shape::Object { .. }) => result_class(id, &shape),
            _ => {
                self.missing.push(id.to_owned());
                "table".to_owned()
            }
        }
    }
}

/// Objects, one of which it is: the fields of each, those not in all of
/// them `or null`.
fn merged(objects: &[&Shape]) -> Shape {
    let mut fields: Vec<(String, Shape)> = Vec::new();
    for object in objects {
        let Shape::Object { fields: own, .. } = object else {
            continue;
        };
        for (name, shape) in own {
            if !fields.iter().any(|(found, _)| found == name) {
                fields.push((name.clone(), shape.clone()));
            }
        }
    }
    let in_all = |name: &str| {
        objects.iter().all(|object| {
            matches!(object, Shape::Object { fields, .. } if fields.iter().any(|(found, _)| found == name))
        })
    };
    let fields = fields
        .into_iter()
        .map(|(name, shape)| {
            let shape = if in_all(&name) {
                shape
            } else {
                Shape::Or(vec![shape, Shape::Null])
            };
            (name, shape)
        })
        .collect();
    Shape::Object { like: None, fields }
}

/// `name` as a field: quoted if it's one of Lua's words.
fn field(name: &str) -> String {
    if KEYWORDS.contains(&name) {
        format!("[\"{name}\"]")
    } else {
        name.to_owned()
    }
}

/// `text` on one line.
fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
#[path = "tests/definitions.rs"]
mod tests;
