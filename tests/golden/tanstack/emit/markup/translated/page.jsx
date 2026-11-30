      <main className="tw-main">
        <div className="tw-div tw-sound">
          <SoundToggle />
        </div>
        <PlansCollapsible />
        <div className="tw-div tw-slot" />
        <div className="tw-div" />
        <h1 className="tw-h1">
          <span className="tw-span">1</span>
          {' '}
          <span className="tw-span">Natural</span>
          <span className="tw-span">{' '}is</span>
        </h1>
        <svg className="tw-svg" aria-hidden="true" viewBox="0 0 24 24">
          <path className="tw-path" d="M4 4h16v16H4z" strokeWidth="2" />
        </svg>
        <core-tabs
          className="tw-core-tabs"
          {...({ 'active-tab': 'one' } as Record<string, string>)}
        >
          <span className="tw-span" slot="tab">One</span>
        </core-tabs>
        <img
          className="tw-img"
          alt="Small"
          src="/image.png?size=small"
          srcSet="/image.png?size=small 1x, /image.png?size=large 2x"
         />
        <div className="tw-p tw-lede" role="paragraph">
          <div className="tw-div tw-block">x</div>
        </div>
      </main>
      <section className="tw-section">
        <PersonCard href="/ana" alt="Ana" src="/ana.png" title="Ana" description="CEO" />
        {' '}
        <PersonCard href="/bo" alt="Bo" src="/bo.png" title="Bo" description="CTO" />
        {' '}
        <PersonCard href="/cy" alt="Cy" src="/cy.png" title="Cy" description="COO" />
      </section>
