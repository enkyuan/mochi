      <main>
        <section className="flows">
          <h2>What it does</h2>
          <div className="flows-stage" aria-hidden="true">
            <div className="flows-graphic flows-graphic--active" data-flow="hold">
              <img alt="" src="/hold.jpg" />
            </div>
            <div className="flows-graphic" aria-hidden="true" data-flow="move">
              <img alt="" src="/move.jpg" />
            </div>
          </div>
          <ProductFlowsToggleGroup />
        </section>
        <section className="install" id="install">
          <InstallTabs />
          <div className="terminal">
            <pre className="command command--active" aria-hidden="false">
              {'npm install mochi'}
            </pre>
            <pre className="command" aria-hidden="true">
              {'bun add mochi'}
            </pre>
          </div>
        </section>
      </main>
