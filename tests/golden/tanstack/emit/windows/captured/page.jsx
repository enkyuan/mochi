      <main>
        <div className="row" id="row">
          <LanguageSelect />
          <OnceAMonthDialog />
          <button
            id="settings"
            type="button"
            command="show-modal"
            commandfor="settings-box"
          >
            Settings
          </button>
          <button
            id="terms"
            type="button"
            command="show-modal"
            commandfor="terms-of-use-dialog"
          >
            Terms
          </button>
          <button id="noting" popoverTarget="note" type="button">Note</button>
          <div id="note" popover="auto">
            <p>Shown by the browser alone.</p>
          </div>
          <TipTooltip />
        </div>
        <SummaryCollapsible />
      </main>
      <dialog className="settings" aria-label="Settings" id="settings-box">
        <p>Nothing to set.</p>
        <button
          id="settings-close"
          type="button"
          command="close"
          commandfor="settings-box"
        >
          Done
        </button>
      </dialog>
      <dialog aria-label="Terms of use" id="terms-of-use-dialog">
        <p>Be kind.</p>
        <button
          id="terms-close"
          type="button"
          command="close"
          commandfor="terms-of-use-dialog"
        >
          Agreed
        </button>
      </dialog>
