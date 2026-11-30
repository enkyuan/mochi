// Decoys for the behaviour survey, written for the test suite. Every statement here would match
// a signature or a motion fact under a text search; none matches the AST shapes the survey uses,
// so src/semantic/js expects 0 effects and 0 signatures from this file.

// Outside any function: script motion is only counted inside a function chain.
document.documentElement.style.colorScheme = "light";
new IntersectionObserver(() => {}).disconnect();

(function () {
  // Signature text inside strings, never as the node shape itself.
  const notes = [
    "window.__THREE__ = 183",
    "window.lenisVersion = 1.3.11",
    "customElements.define(",
    "see #version 300 es below",
    "framerAppearId, in a sentence",
    "data-paper-shader-free",
    "note: WARNING: OrbitControls.js",
    "Riverstone",
    "Google",
    "Rivet",
    "toggle",
    "__data__",
  ];
  // Natural's entry chunk holds `d3-1` as arithmetic on a minified name.
  const d3 = 4;
  const visible = notes.slice(0, d3 - 1);
  const hasData = "data" in { data: visible };

  // A local `$` and a local `jQuery` are symbols, not the library's globals.
  const $ = (selector) => document.querySelector(selector);
  const list = $(".decoys");
  const jQuery = list;
  (function (q) {
    return q;
  })(jQuery);
  const prototype = { jquery: "not a prototype" };

  // Style-like names that are not an element's inline style.
  const settings = { styles: { opacity: 0 }, style: "plain", versions: [] };
  settings.styles.opacity = 1;
  settings.style = "bold";

  // animate() shapes that are not Web Animations: jQuery's four arguments, a map of scalars,
  // and no arguments at all.
  const panel = {
    animate(...args) {
      return args;
    },
  };
  panel.animate({ opacity: 1 }, 200, "swing", null);
  panel.animate({ opacity: 1 });
  panel.animate();

  // A one-shot frame, not a loop.
  requestAnimationFrame(() => list.classList.add("ready"));

  // getContext() without an argument is another API's getter.
  const scrollManager = {
    getContext() {
      return { prototype, hasData, settings };
    },
  };
  scrollManager.getContext();

  // A local class named like the observer is a symbol, not the global.
  function IntersectionObserver(callback) {
    this.callback = callback;
  }
  new IntersectionObserver(() => {});

  // Names, not member accesses or calls.
  const __r3f = 1;
  const gsapVersions = [__r3f];
  settings.versions = gsapVersions;

  // Never called (no `jsx` exists on the page): an intrinsic element with Motion-like props.
  function neverCalled(jsx) {
    return jsx("div", { whileHover: true, initial: 0, animate: 1 });
  }
  return neverCalled;
})();
