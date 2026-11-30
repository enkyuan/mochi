<img src="/a.png" />
<img src="/b.png" alt="image of a cat" />
<a>no href</a>
<a href="#">hash href</a>
<a href="javascript:void(0)">script href</a>
<a href="/empty"></a>
<h2></h2>
<h3 aria-hidden="true">hidden heading</h3>
<button></button>
<label>no control</label>
<iframe src="/frame"></iframe>
<video src="/v.mp4"></video>
<marquee>moving</marquee>
<div role="button">static role</div>
<div role="navigation" aria-foo="x">unknown aria</div>
<nav role="navigation">redundant role</nav>
<div role="notarole">unknown role</div>
<div role="checkbox">missing required aria props</div>
<div tabindex="0">focusable static</div>
<div tabindex="3">positive tabindex</div>
<button role="heading">interactive to non-interactive</button>
<ul role="button"><li>non-interactive to interactive</li></ul>
<input accesskey="s" />
<input autocomplete="nope" type="text" />
<div aria-hidden="yes">bad aria type</div>
<span aria-activedescendant="x">active descendant</span>
<table><tbody><tr><td scope="row">scope on td</td></tr></tbody></table>
<figcaption>outside figure</figcaption>
<map name="m"><area shape="rect" coords="0,0,1,1" href="/x" /></map>
<object data="/o.swf"></object>
<input type="image" src="/i.png" />
<meta role="banner" />
