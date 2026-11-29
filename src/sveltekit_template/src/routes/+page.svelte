<svelte:head>
  <title>Home</title>
  <meta name="viewport" content="width=device-width, initial-scale=1" />
</svelte:head>

<h1 class="underline">Home</h1>
<nav>
  <a href="/docs">Docs</a>
  <a href="/docs/intro">Intro</a>
  <a href="/about/">About</a>
  <a href="/uncaptured">A path that was never captured</a>
  <a href="#missing">A fragment with no target</a>
</nav>
<img src="data:image/gif;base64,R0lGODlhAQABAAAAACw=" width="1" height="1" />
<p {...{ 'xml:lang': 'en' }}>An attribute name with a colon.</p>
<p data-x:y="1">A raw attribute name with a colon.</p>
