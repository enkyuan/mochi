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
        <div className="tw-div" aria-label="Plan" role="radiogroup">
          <div className="tw-div" aria-checked="true" role="radio" tabIndex={0}>Free</div>
          <div className="tw-div" aria-checked="false" role="radio" tabIndex={-1}>Pro</div>
        </div>
        <input
          className="tw-input"
          aria-controls="lb"
          aria-expanded="false"
          aria-label="Search"
          role="combobox"
          type="search"
         />
        <ul className="tw-ul" aria-label="Results" id="lb" role="listbox">
          <li className="tw-li" role="option">One</li>
        </ul>
        <select className="tw-select" aria-label="Country">
          <option className="tw-option">NL</option>
          <option className="tw-option">US</option>
        </select>
        {' '}
        <button
          className="tw-button"
          aria-controls="m1"
          aria-expanded="false"
          aria-haspopup="menu"
        >
          Actions
        </button>
        <div className="tw-div" aria-label="Actions" id="m1" role="menu">
          <button className="tw-button" role="menuitem">Edit</button>
          <button className="tw-button" role="menuitem">Delete</button>
        </div>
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
