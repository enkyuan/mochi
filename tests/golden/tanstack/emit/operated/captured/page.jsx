      <header>
        <MainNavigationMenu />
      </header>
      <main>
        <SortBySelect />
        <ViewRadioGroup />
        <ol className="list list--rows" id="list">
          <li>One</li>
          <li>Two</li>
        </ol>
        <div className="actions" id="row">
          <ActionsMenu />
          <FilterMenu />
          <WhatIsThisPopover />
          <HelpTooltip />
        </div>
        <DocumentMenubar />
        <FrameworkTabs />
        <form>
          <CountryCombobox />
          <EmailField />
          <IAcceptTheTermsCheckbox />
        </form>
        <EditProfileDialog />
        <DeleteAccountAlertDialog />
        <NewsletterDialog />
      </main>
