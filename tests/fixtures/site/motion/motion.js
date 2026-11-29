// Every technique the behaviour survey counts, once each, written for the test suite.
// src/semantic/js and src/semantic/project/inventory.rs test against the exact set this file
// yields: 1 animate, 1 in-view observer, 2 inline style writes, 1 frame loop, a webgl2 and a
// 2d context request, 1 GLSL ES 3 shader and 1 custom element.
(function () {
  function reveal(entries) {
    for (const entry of entries) {
      if (entry.isIntersecting) {
        entry.target.style.opacity = "1";
        entry.target.animate([{ transform: "translateY(8px)" }, { transform: "none" }], {
          duration: 300,
          easing: "ease-out",
        });
      }
    }
  }
  const observer = new IntersectionObserver(reveal, { threshold: 0.2 });
  document.querySelectorAll(".card").forEach((card) => observer.observe(card));

  const dial = document.querySelector(".dial");
  let angle = 0;
  function spin() {
    angle = (angle + 1) % 360;
    dial.style.setProperty("--fixture-angle", angle + "deg");
    requestAnimationFrame(spin);
  }
  // The first frame is scheduled from outside the loop: this call is not a loop itself.
  requestAnimationFrame(spin);

  const fragment = `#version 300 es
precision mediump float;
out vec4 color;
void main() { color = vec4(0.11, 0.17, 0.23, 1.0); }`;
  const gl = document.querySelector("canvas.plane").getContext("webgl2");
  if (gl) {
    const shader = gl.createShader(gl.FRAGMENT_SHADER);
    gl.shaderSource(shader, fragment);
    gl.compileShader(shader);
    gl.clearColor(0.11, 0.17, 0.23, 1);
    gl.clear(gl.COLOR_BUFFER_BIT);
  }
  const sketch = document.querySelector("canvas.sketch").getContext("2d");
  sketch.fillStyle = "#1d2b3a";
  sketch.fillRect(16, 16, 128, 58);

  class FixtureBadge extends HTMLElement {
    connectedCallback() {
      this.textContent = "Badge";
    }
  }
  customElements.define("fixture-badge", FixtureBadge);
})();
