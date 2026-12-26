      <main>
        <ViewToggleGroup />
        <input
          aria-checked="false"
          aria-label="Dark mode"
          role="switch"
          type="checkbox"
         />
        {' '}
        <label>
          Agree{' '}
          <input name="agree" type="checkbox" />
        </label>
        <PlanRadioGroup />
        <SearchCombobox />
        <select aria-label="Country">
          <option>NL</option>
          <option>US</option>
        </select>
        {' '}
        <ActionsMenu />
        <button aria-describedby="tip">Info</button>
        <div id="tip" role="tooltip">More</div>
        <div aria-label="Volume" aria-valuenow={3} role="slider" tabIndex={0} />
        <input aria-label="Name" type="text" />
        <textarea aria-label="Bio" />
        {' '}
        <button type="button">Save</button>
        <a href="/x">Link</a>
        {' '}
        <NotifySwitch />
      </main>
