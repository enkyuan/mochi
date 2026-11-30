// The boundary-space shapes the markup renderer writes (src/semantic/emit/jsx.rs,
// `text_with_boundaries` and the whitespace-only text node rule), as TSX. `whitespace.astro`
// holds the same lines as Astro template markup; the probe compares the two renderings.
export function Whitespace() {
  return (
    <div data-ws="react">
      <p data-case="inline-gap">
        <a href="/a">One</a>
        {' '}
        <a href="/b">Two</a>
      </p>
      <p data-case="text-then-inline">
        Hello{' '}
        <b>bold</b>
        {' '}world
      </p>
      <p data-case="adjacent-inline">
        <span>a</span>
        <span>b</span>
      </p>
      <p data-case="lead-trail">
        {' '}lead and trail{' '}
      </p>
      <p data-case="text-br">
        first line
        <br />
        second line
      </p>
      <pre data-case="pre">
        {"line1\n  line2\n"}
      </pre>
      <p data-case="multiline-text">
        two words
        on two lines
      </p>
    </div>
  )
}
