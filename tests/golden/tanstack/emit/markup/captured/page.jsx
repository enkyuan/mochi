      <main>
        <div className="sound">
          <SoundToggle />
        </div>
        <PlansCollapsible />
        <div
          className="slot"
          style={{ left: '246px', top: '68.5px', '--gap': '3px' } as React.CSSProperties}
         />
        <div />
        <h1>
          <span>1</span>
          {' '}
          <span>Natural</span>
          <span>{' '}is</span>
        </h1>
        <svg aria-hidden="true" viewBox="0 0 24 24">
          <path d="M4 4h16v16H4z" strokeWidth="2" />
        </svg>
        <core-tabs {...({ 'active-tab': 'one' } as Record<string, string>)}>
          <span slot="tab">One</span>
        </core-tabs>
        <img
          alt="Small"
          src="/image.png?size=small"
          srcSet="/image.png?size=small 1x, /image.png?size=large 2x"
         />
        <div className="lede" role="paragraph">
          <div className="block">x</div>
        </div>
      </main>
      <section>
        <PersonCard href="/ana" alt="Ana" src="/ana.png" title="Ana" description="CEO" />
        {' '}
        <PersonCard href="/bo" alt="Bo" src="/bo.png" title="Bo" description="CTO" />
        {' '}
        <PersonCard href="/cy" alt="Cy" src="/cy.png" title="Cy" description="COO" />
      </section>
