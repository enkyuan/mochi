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
        <div aria-label="Plan" role="radiogroup">
          <div aria-checked="true" role="radio" tabIndex={0}>Free</div>
          <div aria-checked="false" role="radio" tabIndex={-1}>Pro</div>
        </div>
        <input
          aria-controls="lb"
          aria-expanded="false"
          aria-label="Search"
          role="combobox"
          type="search"
         />
        <ul aria-label="Results" id="lb" role="listbox">
          <li role="option">One</li>
        </ul>
        <select aria-label="Country">
          <option>NL</option>
          <option>US</option>
        </select>
        {' '}
        <button aria-controls="m1" aria-expanded="false" aria-haspopup="menu">Actions</button>
        <div aria-label="Actions" id="m1" role="menu">
          <button role="menuitem">Edit</button>
          <button role="menuitem">Delete</button>
        </div>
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
