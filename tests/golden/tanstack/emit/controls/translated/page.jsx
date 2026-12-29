      <main className="tw-main">
        <ViewToggleGroup />
        <input
          className="tw-input"
          aria-checked="false"
          aria-label="Dark mode"
          role="switch"
          type="checkbox"
         />
        {' '}
        <label className="tw-label">
          Agree{' '}
          <input className="tw-input" name="agree" type="checkbox" />
        </label>
        <PlanRadioGroup />
        <SearchCombobox />
        <select className="tw-select" aria-label="Country">
          <option className="tw-option">NL</option>
          <option className="tw-option">US</option>
        </select>
        {' '}
        <ActionsMenu />
        <button className="tw-button" aria-describedby="tip">Info</button>
        <div className="tw-div" id="tip" role="tooltip">More</div>
        <div
          className="tw-div"
          aria-label="Volume"
          aria-valuenow={3}
          role="slider"
          tabIndex={0}
         />
        <input className="tw-input" aria-label="Name" type="text" />
        <textarea className="tw-textarea" aria-label="Bio" />
        {' '}
        <button className="tw-button" type="button">Save</button>
        <a className="tw-a" href="/x">Link</a>
        {' '}
        <NotifySwitch />
      </main>
