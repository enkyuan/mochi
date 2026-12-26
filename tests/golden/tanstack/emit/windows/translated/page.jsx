      <main className="tw-main">
        <div className="tw-div tw-row" id="row">
          <LanguageSelect />
          <OnceAMonthDialog />
          <button
            className="tw-button"
            id="settings"
            type="button"
            command="show-modal"
            commandfor="settings-box"
          >
            Settings
          </button>
          <button
            className="tw-button"
            id="terms"
            type="button"
            command="show-modal"
            commandfor="terms-of-use-dialog"
          >
            Terms
          </button>
          <button className="tw-button" id="noting" popoverTarget="note" type="button">Note</button>
          <div className="tw-div" id="note" popover="auto">
            <p className="tw-p">Shown by the browser alone.</p>
          </div>
          <TipTooltip />
        </div>
        <SummaryCollapsible />
      </main>
      <dialog
        className="tw-dialog tw-settings"
        aria-label="Settings"
        id="settings-box"
      >
        <p className="tw-p">Nothing to set.</p>
        <button
          className="tw-button"
          id="settings-close"
          type="button"
          command="close"
          commandfor="settings-box"
        >
          Done
        </button>
      </dialog>
      <dialog
        className="tw-dialog"
        aria-label="Terms of use"
        id="terms-of-use-dialog"
      >
        <p className="tw-p">Be kind.</p>
        <button
          className="tw-button"
          id="terms-close"
          type="button"
          command="close"
          commandfor="terms-of-use-dialog"
        >
          Agreed
        </button>
      </dialog>
