//! The emitted TSX as trees of markup with the code between them, so that parts can be compared,
//! taken out and put back. Code stays the text it was; what it needs from around it is noted.
use anyhow::{Result, ensure};
use oxc_allocator::Allocator;
use oxc_ast::ast::{
    BindingPattern, Declaration, Expression, FormalParameters, ImportDeclarationSpecifier,
    JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXChild, JSXElement, JSXExpression,
    JSXExpressionContainer, JSXFragment, Program, PropertyKey, Statement, TSType,
    VariableDeclarator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_semantic::{Semantic, SemanticBuilder};
use oxc_span::{GetSpan, SourceType, Span};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

/// The attribute that says which captured element a piece of markup is, as `<route>:<node>`. It
/// never reaches a project.
pub const MARK: &str = "data-mochi-node";

/// Which captured element it is. That makes no difference between two pieces of markup.
#[derive(Debug, Clone, Copy, Default)]
pub struct Mark(pub Option<(usize, usize)>);
impl PartialEq for Mark {
    fn eq(&self, _: &Mark) -> bool {
        true
    }
}

/// An element of the source, wherever a copy of it stands.
#[derive(Debug, Clone, Copy, Default)]
pub struct Id(pub usize);
impl PartialEq for Id {
    fn eq(&self, _: &Id) -> bool {
        true
    }
}

thread_local! {
    static NEXT: Cell<usize> = const { Cell::new(1) };
}

pub fn fresh() -> Id {
    NEXT.with(|next| {
        next.set(next.get() + 1);
        Id(next.get())
    })
}

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Element(Element),
    /// What the browser shows, without the escapes of the source.
    Text(String),
    Code(Code),
    /// A prop of the component around it.
    Slot(String),
}

/// `<tag …>…</tag>`; a fragment has no tag.
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub id: Id,
    pub mark: Mark,
    pub tag: String,
    pub attrs: Vec<Attr>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Attr {
    /// `...` for a spread.
    pub name: String,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `disabled`
    Flag,
    Str(String),
    Code(Code),
    Slot(String),
    /// Classes of its own beside those that a prop brings.
    Class {
        base: String,
        slot: String,
    },
    /// Markup for a prop.
    Nodes(Vec<Node>),
    /// This text while the page that the element's `href` names is shown, else nothing.
    Current(String),
    /// Classes, with these while that page is shown and those while another one is.
    CurrentClass {
        base: String,
        said: String,
        other: String,
    },
}

impl Value {
    pub fn is_current(&self) -> bool {
        matches!(self, Value::Current(_) | Value::CurrentClass { .. })
    }
}

/// TypeScript with markup in it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Code {
    pub pieces: Vec<Piece>,
    /// Names that the text reads and does not declare.
    pub uses: BTreeSet<String>,
    /// Names that the text declares for the markup in it.
    pub binds: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Text(String),
    Jsx(Element),
}

/// What a name of a file stands for.
#[derive(Debug, Clone, PartialEq)]
pub enum Decl {
    Import(Import),
    /// Declared at the top of the file.
    Module,
    /// A variable or prop of the component, with its type where the source says it.
    Local(Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Import {
    pub from: String,
    /// `default`, or the name it has there.
    pub name: String,
    pub is_type: bool,
}

/// A file of the project that holds markup.
#[derive(Debug, Clone)]
pub struct Source {
    /// The comments above everything.
    pub header: String,
    pub scope: BTreeMap<String, Decl>,
    /// Everything below the imports.
    pub body: Code,
    /// What it exports, in order; the first is the component.
    pub exports: Vec<String>,
}

impl Code {
    pub fn text(text: impl Into<String>) -> Code {
        Code {
            pieces: vec![Piece::Text(text.into())],
            ..Code::default()
        }
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.pieces.iter().filter_map(|p| match p {
            Piece::Jsx(e) => Some(e),
            Piece::Text(_) => None,
        })
    }

    /// Names from outside that it needs, markup included.
    pub fn free(&self) -> BTreeSet<String> {
        let mut out = self.uses.clone();
        for e in self.elements() {
            out.extend(e.free());
        }
        out.retain(|name| !self.binds.contains(name));
        out
    }
}

impl Element {
    pub fn new(tag: &str) -> Element {
        Element {
            id: fresh(),
            mark: Mark::default(),
            tag: tag.to_owned(),
            attrs: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Is it an element of HTML, not a component or a fragment?
    pub fn is_html(&self) -> bool {
        self.tag.starts_with(|c: char| c.is_ascii_lowercase())
    }

    pub fn attr(&self, name: &str) -> Option<&Value> {
        let mut attrs = self.attrs.iter();
        attrs.find(|a| a.name == name).map(|a| &a.value)
    }

    pub fn str(&self, name: &str) -> Option<&str> {
        match self.attr(name) {
            Some(Value::Str(s)) => Some(s),
            _ => None,
        }
    }

    /// Names from outside that its code and its components need. Slots are not among them.
    pub fn free(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        if self.tag.starts_with(|c: char| c.is_ascii_uppercase()) {
            let head = self.tag.split('.').next().unwrap_or(&self.tag);
            out.insert(head.to_owned());
        }
        for a in &self.attrs {
            match &a.value {
                Value::Code(c) => out.extend(c.free()),
                Value::Nodes(n) => out.extend(free(n)),
                _ => {}
            }
        }
        out.extend(free(&self.children));
        out
    }

    /// Itself and everything below it, the markup in its code included.
    pub fn each<'a>(&'a self, f: &mut dyn FnMut(&'a Element)) {
        f(self);
        for a in &self.attrs {
            match &a.value {
                Value::Code(c) => c.elements().for_each(|e| e.each(f)),
                Value::Nodes(n) => each(n, f),
                _ => {}
            }
        }
        each(&self.children, f);
    }

    /// The same from the inside out.
    pub fn each_mut(&mut self, f: &mut dyn FnMut(&mut Element)) {
        for a in &mut self.attrs {
            match &mut a.value {
                Value::Code(c) => c.each_mut(f),
                Value::Nodes(n) => each_mut(n, f),
                _ => {}
            }
        }
        each_mut(&mut self.children, f);
        f(self);
    }

    /// Every text it shows, in order.
    pub fn texts(&self) -> Vec<&str> {
        fn of<'a>(e: &'a Element, out: &mut Vec<&'a str>) {
            for c in &e.children {
                match c {
                    Node::Text(t) => out.push(t),
                    Node::Element(e) => of(e, out),
                    Node::Code(c) => c.elements().for_each(|e| of(e, out)),
                    Node::Slot(_) => {}
                }
            }
        }
        let mut out = Vec::new();
        of(self, &mut out);
        out
    }
}

fn free(nodes: &[Node]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for n in nodes {
        match n {
            Node::Element(e) => out.extend(e.free()),
            Node::Code(c) => out.extend(c.free()),
            Node::Text(_) | Node::Slot(_) => {}
        }
    }
    out
}

pub fn each<'a>(nodes: &'a [Node], f: &mut dyn FnMut(&'a Element)) {
    for n in nodes {
        match n {
            Node::Element(e) => e.each(f),
            Node::Code(c) => c.elements().for_each(|e| e.each(f)),
            Node::Text(_) | Node::Slot(_) => {}
        }
    }
}

pub fn each_mut(nodes: &mut [Node], f: &mut dyn FnMut(&mut Element)) {
    for n in nodes {
        match n {
            Node::Element(e) => e.each_mut(f),
            Node::Code(c) => c.each_mut(f),
            Node::Text(_) | Node::Slot(_) => {}
        }
    }
}

impl Code {
    pub fn each_mut(&mut self, f: &mut dyn FnMut(&mut Element)) {
        for p in &mut self.pieces {
            if let Piece::Jsx(e) = p {
                e.each_mut(f);
            }
        }
    }
}

/// A text of JSX as React reads it: lines without the blanks around them, joined by one.
fn jsx_text(raw: &str) -> String {
    let lines: Vec<&str> = raw.split('\n').collect();
    let blank = |c: char| matches!(c, ' ' | '\t' | '\r');
    let last = lines.len() - 1;
    let mut out = String::new();
    let shown = |l: &&str| !l.trim_matches(blank).is_empty();
    let final_line = lines.iter().rposition(shown).unwrap_or(0);
    for (i, line) in lines.iter().enumerate() {
        let line = if i > 0 {
            line.trim_start_matches(blank)
        } else {
            line
        };
        let line = if i < last {
            line.trim_end_matches(blank)
        } else {
            line
        };
        if !line.is_empty() {
            out.push_str(line);
            if i < final_line {
                out.push(' ');
            }
        }
    }
    decoded(&out)
}

/// The references that markup is written with, as the characters they stand for.
fn decoded(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let reference = rest.find(';').filter(|end| *end < 12);
        let named = reference.and_then(|end| {
            let name = &rest[1..end];
            let number = name.strip_prefix('#').and_then(|n| {
                match n.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => n.parse().ok(),
                }
                .and_then(char::from_u32)
            });
            let known = match name {
                "nbsp" => Some('\u{a0}'),
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => number,
            };
            known.map(|c| (c, end))
        });
        match named {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

struct Reader<'s> {
    text: &'s str,
    /// Every name that is read, where, and where it is declared if that is in the file.
    names: &'s [(Span, String, Option<Span>)],
}

/// The outermost markup in a piece of the program.
#[derive(Default)]
struct Outermost {
    found: Vec<(Span, Element)>,
}

struct Finder<'r, 's> {
    reader: &'r Reader<'s>,
    out: Outermost,
}

impl<'a> Visit<'a> for Finder<'_, '_> {
    fn visit_jsx_element(&mut self, it: &JSXElement<'a>) {
        self.out.found.push((it.span, self.reader.element(it)));
    }

    fn visit_jsx_fragment(&mut self, it: &JSXFragment<'a>) {
        let mut e = Element::new("");
        e.children = self.reader.children(&it.children);
        self.out.found.push((it.span, e));
    }
}

impl Reader<'_> {
    fn slice(&self, span: Span) -> &str {
        &self.text[span.start as usize..span.end as usize]
    }

    /// The code of a span, with the markup in it.
    fn code(&self, span: Span, e: &Expression<'_>) -> Code {
        let mut finder = Finder {
            reader: self,
            out: Outermost::default(),
        };
        finder.visit_expression(e);
        self.with(span, finder.out)
    }

    fn with(&self, span: Span, outermost: Outermost) -> Code {
        let mut pieces = Vec::new();
        let mut at = span.start;
        let mut spans: Vec<Span> = Vec::new();
        for (own, element) in outermost.found {
            if own.start > at {
                pieces.push(Piece::Text(self.slice(Span::new(at, own.start)).to_owned()));
            }
            at = own.end;
            spans.push(own);
            pieces.push(Piece::Jsx(element));
        }
        if span.end > at {
            pieces.push(Piece::Text(self.slice(Span::new(at, span.end)).to_owned()));
        }
        let inside = |s: Span| s.start >= span.start && s.end <= span.end;
        let in_markup = |s: Span| {
            let mut spans = spans.iter();
            spans.any(|m| s.start >= m.start && s.end <= m.end)
        };
        let mut uses = BTreeSet::new();
        let mut binds = BTreeSet::new();
        for (at, name, declared) in self.names.iter().filter(|(at, ..)| inside(*at)) {
            match declared.filter(|d| inside(*d) && !in_markup(*d)) {
                Some(_) => {
                    binds.insert(name.clone());
                }
                None if in_markup(*at) => {}
                None => {
                    uses.insert(name.clone());
                }
            }
        }
        Code {
            pieces,
            uses,
            binds,
        }
    }

    fn element(&self, it: &JSXElement<'_>) -> Element {
        let mut e = Element::new(self.slice(it.opening_element.name.span()));
        for item in &it.opening_element.attributes {
            match item {
                JSXAttributeItem::SpreadAttribute(s) => {
                    let code = self.code(s.argument.span(), &s.argument);
                    e.attrs.push(Attr {
                        name: "...".into(),
                        value: Value::Code(code),
                    });
                }
                JSXAttributeItem::Attribute(a) => {
                    let name = match &a.name {
                        JSXAttributeName::Identifier(n) => n.name.to_string(),
                        JSXAttributeName::NamespacedName(n) => self.slice(n.span).to_owned(),
                    };
                    let value = match &a.value {
                        None => Value::Flag,
                        Some(JSXAttributeValue::StringLiteral(s)) => {
                            let raw = self.slice(s.span);
                            Value::Str(decoded(&raw[1..raw.len() - 1]))
                        }
                        Some(JSXAttributeValue::ExpressionContainer(c)) => self.value(c),
                        Some(other) => Value::Code(Code::text(self.slice(other.span()))),
                    };
                    if name == MARK {
                        if let Value::Str(s) = &value {
                            let (route, node) = s.split_once(':').unwrap_or(("", ""));
                            e.mark = Mark(route.parse().ok().zip(node.parse().ok()));
                        }
                        continue;
                    }
                    e.attrs.push(Attr { name, value });
                }
            }
        }
        e.children = self.children(&it.children);
        e
    }

    fn value(&self, c: &JSXExpressionContainer<'_>) -> Value {
        if let JSXExpression::StringLiteral(s) = &c.expression {
            return Value::Str(s.value.as_str().unwrap_or_default().to_owned());
        }
        Value::Code(self.contained(c))
    }

    fn contained(&self, c: &JSXExpressionContainer<'_>) -> Code {
        let span = Span::new(c.span.start + 1, c.span.end - 1);
        match c.expression.as_expression() {
            Some(e) => self.code(span, e),
            None => Code::text(self.slice(span)),
        }
    }

    fn children(&self, children: &[JSXChild<'_>]) -> Vec<Node> {
        let mut out: Vec<Node> = Vec::new();
        let say = |out: &mut Vec<Node>, text: String| match out.last_mut() {
            _ if text.is_empty() => {}
            Some(Node::Text(before)) => before.push_str(&text),
            _ => out.push(Node::Text(text)),
        };
        for c in children {
            match c {
                JSXChild::Text(t) => say(&mut out, jsx_text(self.slice(t.span))),
                JSXChild::Element(e) => out.push(Node::Element(self.element(e))),
                JSXChild::Fragment(f) => {
                    let mut e = Element::new("");
                    e.children = self.children(&f.children);
                    out.push(Node::Element(e));
                }
                JSXChild::ExpressionContainer(c) => match &c.expression {
                    JSXExpression::StringLiteral(s) => {
                        say(&mut out, s.value.as_str().unwrap_or_default().to_owned())
                    }
                    _ => out.push(Node::Code(self.contained(c))),
                },
                JSXChild::Spread(s) => out.push(Node::Code(Code::text(self.slice(s.span)))),
            }
        }
        out
    }
}

/// The types that a file gives to what its component takes and keeps.
struct Types<'s> {
    text: &'s str,
    /// Members of the types that the file declares, as they are written.
    members: BTreeMap<String, BTreeMap<String, String>>,
    out: BTreeMap<String, Option<String>>,
}

fn members(text: &str, t: &TSType<'_>) -> Option<BTreeMap<String, String>> {
    match t {
        TSType::TSTypeLiteral(l) => Some(signatures(text, &l.members)),
        _ => None,
    }
}

fn signatures(text: &str, all: &[oxc_ast::ast::TSSignature<'_>]) -> BTreeMap<String, String> {
    let of = |s: &oxc_ast::ast::TSSignature<'_>| {
        let oxc_ast::ast::TSSignature::TSPropertySignature(p) = s else {
            return None;
        };
        let name = p.key.static_name()?.as_str()?.to_owned();
        let t = p.type_annotation.as_ref()?.type_annotation.span();
        let written = &text[t.start as usize..t.end as usize];
        let optional = if p.optional { " | undefined" } else { "" };
        Some((name, format!("{written}{optional}")))
    };
    all.iter().filter_map(of).collect()
}

impl<'a> Visit<'a> for Types<'_> {
    fn visit_formal_parameters(&mut self, it: &FormalParameters<'a>) {
        for p in &it.items {
            let BindingPattern::ObjectPattern(o) = &p.pattern else {
                for name in p.pattern.get_binding_identifiers() {
                    self.out.insert(name.name.to_string(), None);
                }
                continue;
            };
            let known = p.type_annotation.as_ref().and_then(|t| {
                members(self.text, &t.type_annotation).or_else(|| {
                    let s = t.type_annotation.span();
                    let name = &self.text[s.start as usize..s.end as usize];
                    self.members.get(name).cloned()
                })
            });
            for property in &o.properties {
                let key = match &property.key {
                    PropertyKey::StaticIdentifier(i) => i.name.to_string(),
                    _ => String::new(),
                };
                let plain = matches!(property.value, BindingPattern::BindingIdentifier(_));
                let ty = known.as_ref().and_then(|k| k.get(&key)).filter(|_| plain);
                for name in property.value.get_binding_identifiers() {
                    self.out.insert(name.name.to_string(), ty.cloned());
                }
            }
            if let Some(rest) = &o.rest {
                for name in rest.argument.get_binding_identifiers() {
                    self.out.insert(name.name.to_string(), None);
                }
            }
        }
        walk::walk_formal_parameters(self, it);
    }

    fn visit_variable_declarator(&mut self, it: &VariableDeclarator<'a>) {
        let names = it.id.get_binding_identifiers();
        let mut types: Vec<Option<String>> = vec![None; names.len()];
        if let Some(Expression::CallExpression(call)) = &it.init {
            let s = call.callee.span();
            let hook = &self.text[s.start as usize..s.end as usize];
            let given = call.type_arguments.as_ref().and_then(|t| {
                let s = t.params.first()?.span();
                Some(self.text[s.start as usize..s.end as usize].to_owned())
            });
            let first = call.arguments.first().and_then(|a| a.as_expression());
            let guessed = match first {
                Some(Expression::BooleanLiteral(_)) => Some("boolean".to_owned()),
                Some(Expression::StringLiteral(_)) => Some("string".to_owned()),
                Some(Expression::NumericLiteral(_)) => Some("number".to_owned()),
                _ => None,
            };
            match (hook, given.or(guessed)) {
                ("useState", Some(t)) if names.len() == 2 => {
                    types = vec![
                        Some(t.clone()),
                        Some(format!("React.Dispatch<React.SetStateAction<{t}>>")),
                    ];
                }
                ("useRef", Some(t)) if names.len() == 1 => {
                    types = vec![Some(format!("React.RefObject<{t} | null>"))];
                }
                _ => {}
            }
        }
        for (name, ty) in names.iter().zip(types) {
            let name = name.name.to_string();
            let twice = self.out.contains_key(&name);
            self.out.insert(name, ty.filter(|_| !twice));
        }
        walk::walk_variable_declarator(self, it);
    }
}

/// A file as its parts.
pub fn parse(text: &str) -> Result<Source> {
    let arena = Allocator::default();
    let parsed = Parser::new(&arena, text, SourceType::tsx()).parse();
    ensure!(
        parsed.diagnostics.is_empty(),
        "not TypeScript: {:?}",
        parsed.diagnostics.first()
    );
    let program: &Program<'_> = &parsed.program;
    let semantic = SemanticBuilder::new()
        .with_build_nodes(true)
        .build(program)
        .semantic;
    let names = names(&semantic);
    let mut scope = BTreeMap::new();
    let mut types = Types {
        text,
        members: BTreeMap::new(),
        out: BTreeMap::new(),
    };
    let mut exports = Vec::new();
    let mut from = program.body.first().map_or(0, |s| s.span().start);
    let header = text[..from as usize].trim_end().to_owned();
    let mut top = |name: String| {
        scope.insert(name, Decl::Module);
    };
    let mut imports: Vec<(String, Import)> = Vec::new();
    for s in &program.body {
        let declaration = match s {
            Statement::ImportDeclaration(i) => {
                from = i.span.end;
                for one in i.specifiers.iter().flatten() {
                    let (name, is_type) = match one {
                        ImportDeclarationSpecifier::ImportSpecifier(s) => {
                            (s.imported.name().to_string(), s.import_kind.is_type())
                        }
                        ImportDeclarationSpecifier::ImportDefaultSpecifier(_) => {
                            ("default".to_owned(), false)
                        }
                        ImportDeclarationSpecifier::ImportNamespaceSpecifier(_) => {
                            ("*".to_owned(), false)
                        }
                    };
                    let import = Import {
                        from: i.source.value.as_str().unwrap_or_default().to_owned(),
                        name,
                        is_type: is_type || i.import_kind.is_type(),
                    };
                    imports.push((one.local().name.to_string(), import));
                }
                continue;
            }
            Statement::ExportDeclaration(e) => {
                exports.extend(e.declaration.id().map(|id| id.name.to_string()));
                Some(&e.declaration)
            }
            s => s.as_declaration(),
        };
        match declaration {
            Some(Declaration::TSTypeAliasDeclaration(t)) => {
                if let Some(m) = members(text, &t.type_annotation) {
                    types.members.insert(t.id.name.to_string(), m);
                }
                top(t.id.name.to_string());
            }
            Some(Declaration::TSInterfaceDeclaration(t)) => {
                let m = signatures(text, &t.body.body);
                types.members.insert(t.id.name.to_string(), m);
                top(t.id.name.to_string());
            }
            Some(Declaration::VariableDeclaration(v)) => {
                for d in &v.declarations {
                    let ids = d.id.get_binding_identifiers();
                    ids.iter().for_each(|id| top(id.name.to_string()));
                }
            }
            Some(d) => {
                if let Some(id) = d.id() {
                    top(id.name.to_string());
                }
            }
            None => {}
        }
    }
    types.visit_program(program);
    for (name, ty) in types.out {
        scope.entry(name).or_insert(Decl::Local(ty));
    }
    for (name, import) in imports {
        scope.insert(name, Decl::Import(import));
    }
    let reader = Reader {
        text,
        names: &names,
    };
    let mut finder = Finder {
        reader: &reader,
        out: Outermost::default(),
    };
    finder.visit_program(program);
    let found = finder.out;
    let mut body = reader.with(Span::new(from, text.len() as u32), found);
    if let Some(Piece::Text(t)) = body.pieces.first_mut() {
        *t = t.trim_start().to_owned();
    }
    Ok(Source {
        header,
        scope,
        body,
        exports,
    })
}

fn names(semantic: &Semantic<'_>) -> Vec<(Span, String, Option<Span>)> {
    let scoping = semantic.scoping();
    let mut out = Vec::new();
    for symbol in scoping.symbol_ids() {
        let declared = scoping.symbol_span(symbol);
        let name = scoping.symbol_name(symbol).to_string();
        out.push((declared, name.clone(), Some(declared)));
        for r in semantic.symbol_references(symbol) {
            out.push((semantic.reference_span(r), name.clone(), Some(declared)));
        }
    }
    for (name, references) in scoping.root_unresolved_references() {
        for r in references {
            let r = scoping.get_reference(*r);
            out.push((semantic.reference_span(r), name.to_string(), None));
        }
    }
    out
}
