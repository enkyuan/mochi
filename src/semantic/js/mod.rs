//! Facts recovered from an original React bundle with oxc: JSX call sites with
//! their static props, `useState` state machines, the handlers that move them,
//! and effects that lock scroll, close on Escape or on a media query. Script motion
//! (`.animate()`, observers, inline style writes, frame loops) is recorded where it sits
//! in a function chain, and library and technique signatures are recorded per file.
//! Everything is resolved through oxc symbol tables and AST node shapes, never by
//! matching minified names or searching the source text.
mod extract;

use serde::Serialize;
use std::collections::BTreeMap;

pub use extract::extract;

pub type StateId = usize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Lit {
    Bool(bool),
    Num(f64),
    Str(String),
    Null,
    Undefined,
}

#[derive(Debug, Clone, Serialize)]
pub struct StateVar {
    pub id: StateId,
    /// Binding names in the bundle (minified), kept only as provenance.
    pub name: String,
    pub setter: String,
    pub initial: Option<Lit>,
    /// Source text of a non-literal initializer.
    pub initial_source: Option<String>,
    pub line: usize,
    pub function: usize,
}

/// Where a handler's or binding's key comes from.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KeyRef {
    /// The item parameter of the `n`th `.map` callback; `items` when the array is a static literal.
    LoopItem {
        loop_id: usize,
        items: Option<Vec<String>>,
    },
    /// The index parameter of a `.map` callback.
    LoopIndex {
        loop_id: usize,
    },
    /// A literal passed at the call site (`toggle("products")`).
    Literal {
        value: Lit,
    },
    Unknown {
        source: String,
    },
}

/// A summary of an expression, only as precise as the rules need.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Ex {
    Lit {
        value: Lit,
    },
    State {
        state: StateId,
    },
    Key {
        key: KeyRef,
    },
    Not {
        arg: Box<Ex>,
    },
    Eq {
        left: Box<Ex>,
        right: Box<Ex>,
    },
    Cond {
        test: Box<Ex>,
        then: Box<Ex>,
        otherwise: Box<Ex>,
    },
    And {
        left: Box<Ex>,
        right: Box<Ex>,
    },
    Other {
        source: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StateEffect {
    Set {
        state: StateId,
        value: Ex,
    },
    /// `set(v => !v)` / `set(!state)`.
    Toggle {
        state: StateId,
    },
    /// `set(key)`.
    SetKey {
        state: StateId,
        key: KeyRef,
    },
    /// `set(v => v === key ? null : key)`.
    ToggleKey {
        state: StateId,
        key: KeyRef,
    },
    Other {
        state: StateId,
        source: String,
    },
}

impl StateEffect {
    pub fn state(&self) -> StateId {
        match self {
            Self::Set { state, .. }
            | Self::Toggle { state }
            | Self::SetKey { state, .. }
            | Self::ToggleKey { state, .. }
            | Self::Other { state, .. } => *state,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Handler {
    pub event: String,
    pub effects: Vec<StateEffect>,
}

/// One `jsx(tag, props)` call.
#[derive(Debug, Clone, Serialize)]
pub struct Site {
    pub id: usize,
    pub line: usize,
    pub tag: String,
    /// `true` when the tag is a string literal (an intrinsic element).
    pub intrinsic: bool,
    /// Whitespace separated class tokens that are present whatever the state.
    pub class_tokens: Vec<String>,
    /// Class tokens added by a state-dependent branch of a template or ternary.
    pub class_conditional: Vec<(String, Ex)>,
    pub static_props: BTreeMap<String, String>,
    pub bindings: Vec<(String, Ex)>,
    /// `...cond && { prop: value }` spreads.
    pub conditional_props: Vec<(Ex, Vec<(String, Ex)>)>,
    pub handlers: Vec<Handler>,
    pub function: usize,
    pub loops: Vec<usize>,
    /// Sites passed as this site's `children` (including through hoisted variables).
    pub children: Vec<usize>,
    pub parent: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EffectFact {
    /// `document.body.style.overflow = <state ? "hidden" : "">`.
    ScrollLock { state: StateId },
    /// A `keydown` listener testing `.key === "Escape"` that runs these effects.
    EscapeKey { effects: Vec<StateEffect> },
    /// `matchMedia(query)` change listener running these effects.
    MediaQuery {
        query: String,
        /// `Some(false)`: the listener acts only once the query stops matching
        /// (`e.matches || close()`); `Some(true)`: only while it matches; `None`: unguarded.
        when_matches: Option<bool>,
        effects: Vec<StateEffect>,
    },
    /// `useEffect(fn, deps)` whose body only moves state: runs `effects` when `deps`
    /// (non-state values, source text) change.
    DepsChange {
        deps: Vec<String>,
        /// `false` when the body only moves state under a condition (`if (x) set(..)`).
        unconditional: bool,
        effects: Vec<StateEffect>,
    },
    /// `el.animate(keyframes, options?)` (Web Animations): an array of keyframes, an object
    /// with an array value, or a computed value; one or two arguments, on a receiver that is
    /// not a jQuery call. Keyframes and timing are not carried (decision D07: the controller
    /// is recovered, not re-expressed).
    Animate,
    /// `new IntersectionObserver(callback, ..)` with a callback that resolves to a function.
    InViewObserver,
    /// A write to an element's inline style: `x.style.p = v`, `x.style[k] = v`,
    /// `x.style.setProperty(..)` or `Object.assign(x.style, ..)`.
    InlineStyleWrite,
    /// `requestAnimationFrame(f)` called inside `f` itself: a self-scheduling frame loop.
    FrameLoop,
}

impl EffectFact {
    /// The script-motion kinds, by their report name; `None` for the state effects.
    pub fn motion_kind(&self) -> Option<&'static str> {
        Some(match self {
            Self::Animate => "animate",
            Self::InViewObserver => "in_view_observer",
            Self::InlineStyleWrite => "inline_style_write",
            Self::FrameLoop => "frame_loop",
            _ => return None,
        })
    }
}

/// How far a library or technique is evidenced: in a file ([`JsFacts::signatures`] holds the
/// first two) or on a captured route (the inventory adds the third from the captured DOM).
/// Decision D24: only [`Level::Rendered`] means the route uses the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// The library's own code is in a chunk the route loads.
    Bundled,
    /// A call into it (or a technique's API call) is in a chunk the route loads.
    CallSite,
    /// The captured route shows its output (an attribute or class it sets, an element it draws).
    Rendered,
}

/// One structural match of a library or technique signature in a script.
#[derive(Debug, Clone, Serialize)]
pub struct Signature {
    /// A library (`three`, `r3f`, `motion`, `lenis`, `gsap`, `jquery`, `d3`, ...) or a
    /// technique (`custom-element`, `canvas-context`, `glsl-es3`).
    pub name: &'static str,
    pub level: Level,
    /// The AST shape that matched, written like source (`window.__THREE__ = ..`).
    pub matched: &'static str,
    /// Byte offset of the matched node in the file.
    pub offset: u32,
    pub line: usize,
    /// Version, defined element name or context kind, when a literal gives it.
    pub detail: Option<String>,
}

/// An effect-like fact found anywhere in the bundle, with the chain of
/// enclosing functions (innermost last) so it can be tied to a component's state.
#[derive(Debug, Clone, Serialize)]
pub struct EffectRecord {
    pub line: usize,
    pub chain: Vec<usize>,
    pub fact: EffectFact,
}

#[derive(Debug, Clone, Serialize)]
pub struct FnInfo {
    pub id: usize,
    /// Declared name in the bundle (often minified), provenance only.
    pub name: Option<String>,
    /// Keys of a destructured first parameter: real prop names survive minification.
    pub prop_names: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct JsFacts {
    pub file: String,
    pub states: Vec<StateVar>,
    pub sites: Vec<Site>,
    pub effects: Vec<EffectRecord>,
    pub functions: Vec<FnInfo>,
    pub loops: Vec<LoopInfo>,
    /// Library and technique signatures, in source order.
    pub signatures: Vec<Signature>,
    /// Module specifiers of static `import` declarations and of `import("..")` with a literal.
    pub imports: Vec<String>,
    pub parse_errors: usize,
    /// Why a script the page loaded was not read (too large, missing from `site/`, unreadable).
    pub skipped_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LoopInfo {
    pub id: usize,
    pub line: usize,
    pub items: Option<Vec<String>>,
    /// Source of the mapped expression (e.g. a destructured prop), provenance.
    pub source: String,
}

impl JsFacts {
    pub fn state(&self, id: StateId) -> &StateVar {
        &self.states[id]
    }
}

/// One positive snippet and one decoy per fact kind and per signature. A decoy is text a search
/// for the signature would hit; the AST rules must give it 0 hits.
#[cfg(test)]
mod tests {
    use super::*;

    fn motion(source: &str) -> Vec<&'static str> {
        let f = extract("t.js", source);
        assert_eq!(f.parse_errors, 0, "{source}");
        f.effects
            .iter()
            .filter_map(|e| e.fact.motion_kind())
            .collect()
    }
    fn sigs(source: &str) -> Vec<(&'static str, Level, Option<String>)> {
        let f = extract("t.js", source);
        assert_eq!(f.parse_errors, 0, "{source}");
        f.signatures
            .iter()
            .map(|s| (s.name, s.level, s.detail.clone()))
            .collect()
    }
    fn bundled(name: &'static str, detail: Option<&str>) -> (&'static str, Level, Option<String>) {
        (name, Level::Bundled, detail.map(str::to_owned))
    }
    fn call(name: &'static str, detail: Option<&str>) -> (&'static str, Level, Option<String>) {
        (name, Level::CallSite, detail.map(str::to_owned))
    }

    #[test]
    fn animate_needs_keyframes_one_or_two_arguments_and_a_function() {
        let positive = "function f(el, frames) {
            el.animate([{ opacity: 0 }, { opacity: 1 }], 200);
            el.animate({ opacity: [0, 1] });
            el.animate(frames, { duration: 300 });
        }";
        assert_eq!(motion(positive), ["animate"; 3]);
        let decoy = "function f(el, done) {
            $(el).animate([1], 2);
            el.animate({ opacity: 1 }, 200, 'swing', done);
            el.animate([{ opacity: 0 }], 200, 'swing', done);
            el.animate({ opacity: 1 });
            const k = { opacity: 1 };
            el.animate(k);
            el.animate();
            animate(el, { x: 1 });
        }
        document.body.animate([{ opacity: 0 }], 1);";
        assert_eq!(motion(decoy), Vec::<&str>::new());
    }

    #[test]
    fn an_observer_is_the_global_constructed_with_a_callback_inside_a_function() {
        let positive = "function f() {
            new IntersectionObserver((entries) => entries, { threshold: 0.5 });
            new window.IntersectionObserver(onEntries);
            function onEntries() {}
        }";
        assert_eq!(motion(positive), ["in_view_observer"; 2]);
        let decoy = "new IntersectionObserver(() => {});
        function f(options) {
            new IntersectionObserver();
            new IntersectionObserver(options);
            return typeof IntersectionObserver;
        }
        function g() {
            function IntersectionObserver(cb) { this.cb = cb; }
            return new IntersectionObserver(() => {});
        }";
        assert_eq!(motion(decoy), Vec::<&str>::new());
    }

    #[test]
    fn inline_style_writes_are_properties_of_style_and_a_scroll_lock_is_not_one() {
        let positive = "function f(el) {
            el.style.opacity = '0';
            el.style['transform'] = 'none';
            el.style.setProperty('--x', '1');
            Object.assign(el.style, { opacity: 1 });
        }";
        assert_eq!(motion(positive), ["inline_style_write"; 4]);
        let decoy = "document.body.style.color = 'red';
        function f(o) {
            o.styles.opacity = 0;
            o.style = 'bold';
            Object.assign(o.styles, {});
            o.setProperty('a', 'b');
            o.attrs.setProperty('a', 'b');
            return o.style.opacity;
        }
        function C() {
            const [open, setOpen] = useState(false);
            useEffect(() => { document.body.style.overflow = open ? 'hidden' : ''; }, [open]);
            return setOpen;
        }";
        assert_eq!(motion(decoy), Vec::<&str>::new());
        let lock = extract("t.js", decoy);
        assert!(
            lock.effects
                .iter()
                .any(|e| matches!(e.fact, EffectFact::ScrollLock { .. }))
        );
    }

    #[test]
    fn a_frame_loop_schedules_the_function_it_runs_in() {
        let positive = "function tick() { requestAnimationFrame(tick); }
        const loop = () => { window.requestAnimationFrame(loop); };";
        assert_eq!(motion(positive), ["frame_loop"; 2]);
        let decoy = "function f(go) {
            requestAnimationFrame(() => go());
            requestAnimationFrame(other);
        }
        function other() {}
        requestAnimationFrame(other);
        function g() {
            function requestAnimationFrame(f) { return f; }
            function tick() { requestAnimationFrame(tick); }
            return tick;
        }";
        assert_eq!(motion(decoy), Vec::<&str>::new());
    }

    #[test]
    fn library_signatures_are_node_shapes_with_their_literal_versions() {
        let three = "const REVISION = '183';
        if (window.__THREE__) console.warn('twice'); else window.__THREE__ = REVISION;
        function attach(o) { return o.__r3f; }
        console.warn('WARNING: OrbitControls.js encountered an unknown camera type');
        console.warn('PCSShadows: could not patch shader');";
        assert_eq!(
            sigs(three),
            [
                bundled("three", Some("183")),
                bundled("r3f", None),
                bundled("orbit-controls", None),
                bundled("pcss-soft-shadows", None),
            ]
        );
        let others = "var version = '1.3.29';
        function Lenis() { window.lenisVersion = version; }
        const id = 'framerAppearId';
        function install(win) { (win.gsapVersions || (win.gsapVersions = [])).push(1); }
        function register(gsap, ST) { gsap.core.globals('ScrollTrigger', ST); }
        var jv = '3.7.1';
        jQuery.fn = jQuery.prototype = { jquery: jv, constructor: jQuery };
        function has(node) { return '__data__' in node; }
        function mount(el) { el.setAttribute('data-paper-shader', ''); }";
        assert_eq!(
            sigs(others),
            [
                bundled("lenis", Some("1.3.29")),
                bundled("motion", None),
                bundled("gsap", None),
                bundled("gsap-scrolltrigger", None),
                bundled("jquery", Some("3.7.1")),
                bundled("d3", None),
                bundled("paper-shaders", None),
            ]
        );
        // A library's own code counts once per file and shape.
        assert_eq!(
            sigs("function a(o) { return o.__r3f || o.__r3f; }").len(),
            1
        );
    }

    #[test]
    fn library_signature_text_in_strings_and_names_has_no_hits() {
        let decoy = include_str!("../../../tests/fixtures/site/decoy/decoy.js");
        let f = extract("decoy/decoy.js", decoy);
        assert_eq!(f.parse_errors, 0);
        assert_eq!(f.signatures.len(), 0, "{:#?}", f.signatures);
        assert_eq!(motion(decoy), Vec::<&str>::new());
        let more = "const s = 'window.__THREE__ = 1'; globalThis.__THREE__ = 1;
        self.lenisVersion = '1'; window.lenis = {}; const lenisVersion = '1';
        function g(core, D) { core.globals('Draggable', D); globals('ScrollTrigger'); }
        function h(node) { return node.__data__ || ['__data__'] || ('data' in node); }
        const proto = { jquery: '3' };
        const p = 'PCSS'; const o = 'OrbitControls';";
        assert_eq!(sigs(more), []);
    }

    #[test]
    fn jquery_call_sites_are_calls_of_the_global_or_iifes_handed_it() {
        let positive = "jQuery(document);
        $('.a');
        (function ($) { $('.b'); })(jQuery, undefined);";
        assert_eq!(sigs(positive), vec![call("jquery", None); 3]);
        let decoy = "const $ = (s) => document.querySelector(s); $('.a');
        function f(jQuery) { (function (q) { return q; })(jQuery); return jQuery('.b'); }";
        assert_eq!(sigs(decoy), []);
    }

    #[test]
    fn motion_call_sites_are_component_jsx_calls_with_motion_props() {
        let positive = "function C(m) {
            jsx(m.div, { initial: { opacity: 0 }, animate: { opacity: 1 } });
            return jsxs(Card, { whileInView: { y: 0 }, children: [] });
        }";
        assert_eq!(sigs(positive), vec![call("motion", None); 2]);
        let decoy = "function C(m) {
            jsx('div', { whileHover: true, initial: 0, animate: 1 });
            return jsx(m.div, { animate: true, className: 'whileInView' });
        }";
        assert_eq!(sigs(decoy), []);
    }

    #[test]
    fn technique_call_sites_name_the_element_and_the_context_kind() {
        let positive = "customElements.define('x-a', class extends HTMLElement {});
        window.customElements.define(`x-b`, class extends HTMLElement {});
        function draw(c) {
            c.getContext('2d');
            c.getContext(`webgl2`);
            const K = 'webgl';
            c.getContext(K);
            function wrap(kind, attrs) { return c.getContext(kind, attrs); }
            return wrap('webgl2', {});
        }
        const fragment = '#version 300 es\\nvoid main() {}';
        const vertex = (x) => `#version 300 es
        ${x}`;";
        assert_eq!(
            sigs(positive),
            [
                call("custom-element", Some("x-a")),
                call("custom-element", Some("x-b")),
                call("canvas-context", Some("2d")),
                call("canvas-context", Some("webgl2")),
                call("canvas-context", Some("webgl")),
                call("canvas-context", Some("webgl2")),
                bundled("glsl-es3", None),
                bundled("glsl-es3", None),
            ]
        );
        let decoy = "registry.define('x-c', C); define('x-d', D);
        manager.getContext(); getContext('2d');
        const a = 'see #version 300 es'; const b = '#version 100';";
        assert_eq!(sigs(decoy), []);
    }

    #[test]
    fn the_fixture_motion_page_yields_exactly_its_documented_set() {
        let f = extract(
            "motion/motion.js",
            include_str!("../../../tests/fixtures/site/motion/motion.js"),
        );
        assert_eq!(f.parse_errors, 0);
        let mut kinds: Vec<&str> = f
            .effects
            .iter()
            .filter_map(|e| e.fact.motion_kind())
            .collect();
        kinds.sort();
        assert_eq!(
            kinds,
            [
                "animate",
                "frame_loop",
                "in_view_observer",
                "inline_style_write",
                "inline_style_write"
            ]
        );
        let found: Vec<_> = f
            .signatures
            .iter()
            .map(|s| (s.name, s.level, s.detail.clone()))
            .collect();
        assert_eq!(
            found,
            [
                bundled("glsl-es3", None),
                call("canvas-context", Some("webgl2")),
                call("canvas-context", Some("2d")),
                call("custom-element", Some("fixture-badge")),
            ]
        );
        // Every fact sits in a function chain below the module.
        assert!(f.effects.iter().all(|e| e.chain.iter().any(|c| *c != 0)));
    }

    #[test]
    fn two_extractions_of_the_same_source_are_equal() {
        let source = include_str!("../../../tests/fixtures/site/motion/motion.js");
        let a = serde_json::to_string(&extract("m.js", source)).unwrap();
        let b = serde_json::to_string(&extract("m.js", source)).unwrap();
        assert_eq!(a, b);
    }
}
