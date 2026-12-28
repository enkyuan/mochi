//! What the components of operated controls hold, and that nothing a page says becomes code.
#[path = "support/operated.rs"]
mod operated;

use mochi::semantic::PageAnalysis;
use mochi::semantic::emit::{self, EmitOptions, Emitted, StyleBridge};
use mochi::semantic::ir::Doc;
use operated::{Did, click, hover, operated};
use oxc_allocator::Allocator;
use oxc_ast::ast::IdentifierReference;
use oxc_ast_visit::Visit;
use oxc_parser::Parser;
use oxc_span::SourceType;

/// The class names of the page with the looks of every state, as the translated ones have them.
struct Translated;
impl StyleBridge for Translated {
    fn class_name(&self, _: &Doc, _: usize, original: &[String]) -> String {
        original.join(" ")
    }
    fn translates_states(&self) -> bool {
        true
    }
}

/// What a page can say that would be code if it were written as such.
const CODE: &str = "PAGE";

#[derive(Default)]
struct Names(Vec<String>);
impl<'a> Visit<'a> for Names {
    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        self.0.push(it.name.to_string());
    }
}

/// Every file is TypeScript, and what the page says is only ever text in it.
fn check(e: &Emitted) {
    let page = e.page.iter().map(|page| {
        let source = format!("const page = <>{}</>", page.jsx);
        ("page.tsx".to_owned(), source)
    });
    for (path, source) in e.files.clone().into_iter().chain(page) {
        let allocator = Allocator::default();
        let parsed = Parser::new(&allocator, &source, SourceType::tsx()).parse();
        let errors: Vec<String> = parsed.diagnostics.iter().map(|e| e.to_string()).collect();
        assert!(errors.is_empty(), "{path}: {errors:?}\n{source}");
        let mut names = Names::default();
        names.visit_program(&parsed.program);
        let runs = names.0.iter().any(|n| n == CODE);
        assert!(!runs, "{path} runs what the page says:\n{source}");
    }
}

fn emit_with(doc: Doc, style: &dyn StyleBridge) -> Emitted {
    let a = PageAnalysis::from_parts("page", doc, Vec::new());
    let options = EmitOptions {
        style,
        page: true,
        ..Default::default()
    };
    let e = emit::emit(&a, &options);
    check(&e);
    e
}

/// The page and its components, checked. The components are the ones of a translated page.
fn written(html: &str, states: &[Did<'_>]) -> Emitted {
    emit_with(operated(html, states), &emit::OriginalClasses);
    emit_with(operated(html, states), &Translated)
}

/// The source of the one component that is called this.
fn source<'e>(e: &'e Emitted, name: &str) -> &'e str {
    let named = e.components.iter().find(|c| c.name == name);
    let Some(component) = named else {
        let names: Vec<&str> = e.components.iter().map(|c| c.name.as_str()).collect();
        panic!("no {name} among {names:?}; not written: {:?}", e.skipped);
    };
    &e.files[&component.file]
}

fn has(source: &str, all: &[&str]) {
    for want in all {
        assert!(source.contains(want), "{want}:\n{source}");
    }
}

fn has_not(source: &str, all: &[&str]) {
    for not in all {
        assert!(!source.contains(not), "{not}:\n{source}");
    }
}

/// The names of all components, in the order of the page.
fn names(e: &Emitted) -> Vec<&str> {
    e.components.iter().map(|c| c.name.as_str()).collect()
}

/// What the report says is not done by the component that is called this.
fn gaps<'e>(e: &'e Emitted, name: &str) -> &'e [String] {
    let component = e.components.iter().find(|c| c.name == name).unwrap();
    &component.gaps
}

#[test]
fn a_text_that_takes_the_place_of_a_picture_is_a_text() {
    let svg = r#"<svg ref="icon" css="display: inline" viewBox="0 0 8 8"><path d="M0 0" /></svg>"#;
    let text = "PAGE.run('it') + `${PAGE}`";
    let page = format!(r#"<main><button ref="play" class="player">{svg}</button></main>"#);
    let e = written(&page, &[click("play").removes("icon").adds("play", text)]);
    let want = [
        r"{active ? 'PAGE.run(\'it\') + `${PAGE}`' : (",
        "        <svg viewBox=\"0 0 8 8\">\n",
    ];
    has(source(&e, "PlayerButton"), &want);
    // One picture for another, with a text beside them that changes as well.
    let page = format!(r#"<main><button ref="play" class="player">{svg} PAGE()</button></main>"#);
    let pause = r#"<svg css="display: inline" viewBox="0 0 9 9"><path d="M1 1" /></svg>"#;
    let did = click("play").removes("icon").says("play", " {PAGE}");
    let e = written(&page, &[did.adds_before("play", "icon", pause)]);
    let want = [
        "<svg viewBox=\"0 0 9 9\">",
        "      ) : (\n        <svg viewBox=\"0 0 8 8\">",
        "{active ? ' {PAGE}' : ' PAGE()'}",
    ];
    has(source(&e, "PageButton"), &want);
}

#[test]
fn names_a_page_made_up_are_no_code() {
    // A template that a script reads in the page, names that would be expressions, and tags that
    // no browser knows.
    let page = r#"<main data-component="Card
        PAGE.run()"><p x-transition.opacity="PAGE" x-{...[PAGE]}y="1" @click="PAGE()" :class="PAGE"
          ref="PAGE" key="PAGE" children="PAGE" v-on:click.once="PAGE" data-x{PAGE}="PAGE" on-x="PAGE">Text</p>
        <x-{PAGE}>One</x-{PAGE}><blink>Two</blink><m²>Three</m²><font color="red">Four</font></main>"#;
    let e = written(page, &[]);
    let body = &e.page.as_ref().unwrap().jsx;
    has(
        body,
        &[
            "'x-transition.opacity': 'PAGE'",
            "'x-{...[page]}y': '1'",
            "'@click': 'PAGE()'",
            "<span>One</span>",
            "<blink>Two</blink>",
        ],
    );
    for left_out in ["ref", "key", "children"] {
        assert!(
            !body.contains(&format!("{left_out}: ")),
            "{left_out}: {body}"
        );
    }
    let types = &e.files["src/types/custom-elements.d.ts"];
    has(types, &["'blink': ", "'font': "]);
    // Several alike become a component, which says where its name is from.
    let cards = ["One", "Two", "Three"].map(|name| {
        format!(
            "<a data-component=\"Card\u{2028}PAGE()\" href=\"/{name}\" x-{{PAGE}}=\"{name}\"><h3>{name}</h3><p>About {name}</p></a>"
        )
    });
    let e = written(&format!("<main>{}</main>", cards.concat()), &[]);
    assert_eq!(e.group_components.len(), 1, "{:?}", e.skipped_groups);
}

#[test]
fn a_class_that_begins_with_a_digit_names_nothing() {
    let cards = ["One", "Two", "Three"]
        .map(|name| format!(r#"<li class="3d-card"><h3>{name}</h3><p>About {name}</p></li>"#));
    let page = format!(
        r#"<main><ul data-component="Shelf">{}</ul></main>"#,
        cards.concat()
    );
    let e = written(&page, &[]);
    let names: Vec<&str> = e.group_components.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["ShelfItem"], "{:?}", e.skipped_groups);
}

#[test]
fn a_name_in_any_script_is_a_name() {
    let menu = |id: &str, name: &str| {
        format!(
            r#"<div ref="{id}-box"><button ref="{id}" aria-haspopup="menu">{name}</button></div>"#
        )
    };
    let page = format!(
        "<main>{}{}{}</main>",
        menu("a", "Menü"),
        menu("b", "Меню"),
        menu("c", "言語")
    );
    let list = r#"<div role="menu"><button role="menuitem">Über uns</button><button role="menuitem">О нас</button></div>"#;
    let shows = [("a", "a-box"), ("b", "b-box"), ("c", "c-box")];
    let e = written(
        &page,
        &shows.map(|(id, around)| click(id).adds(around, list)),
    );
    let all = names(&e);
    assert_eq!(all.len(), 3, "{all:?}");
    assert_eq!(&all[..2], ["Menu", "MeniuMenu"], "{all:?}");
    has(source(&e, "Menu"), &["Menü\n", "Über uns\n", "О нас\n"]);
}

#[test]
fn questions_without_a_list_are_one_accordion() {
    let page = r#"<main><section class="faq"><h2>Questions</h2>
        <button ref="q1" aria-expanded="false">What is it?</button><div ref="a1" css="display: none">A tool.</div>
        <button ref="q2" aria-expanded="false">What does it cost?</button><div ref="a2" css="display: none">Nothing.</div>
        <button ref="q3" aria-expanded="false">Who is it for?</button><div ref="a3" css="display: none">You.</div>
        </section></main>"#;
    let opens = |q, a| {
        click(q)
            .sets(q, "aria-expanded", "true")
            .sets(a, "class", "on")
    };
    let e = written(
        page,
        &[opens("q1", "a1"), opens("q2", "a2"), opens("q3", "a3")],
    );
    assert_eq!(names(&e).len(), 1, "{:?}", names(&e));
    let accordion = source(&e, names(&e)[0]);
    has(
        accordion,
        &[
            "What is it?",
            "A tool.",
            "What does it cost?",
            "Nothing.",
            "Who is it for?",
            "You.",
        ],
    );
    assert_eq!(
        accordion.matches("<AccordionItem").count(),
        3,
        "{accordion}"
    );
    // The heading is the page's or the component's, but said once.
    let body = &e.page.as_ref().unwrap().jsx;
    let all = format!("{accordion}{body}");
    assert_eq!(
        all.matches("Questions").count() - all.matches("QuestionsAccordion").count(),
        1,
        "{all}"
    );
}

#[test]
fn an_answer_that_comes_with_the_click_is_written() {
    let page = r#"<main><div class="faq"><h3><button ref="q1" aria-expanded="false" aria-controls="p1">What is it?</button></h3>
        <div id="p1" css="display: none"></div>
        <h3><button ref="q2" aria-expanded="false" aria-controls="p2">What does it cost?</button></h3>
        <div id="p2" css="display: none"></div></div>
        <div class="more"><button ref="more" aria-expanded="false" aria-controls="rest">More</button><div id="rest" css="display: none"></div></div></main>"#;
    let opens = |q, a, text| {
        click(q)
            .sets(q, "aria-expanded", "true")
            .sets(a, "class", "on")
            .adds(a, text)
    };
    let e = written(
        page,
        &[
            opens("q1", "p1", "<p>A tool.</p>"),
            opens("q2", "p2", "<p>Nothing.</p>"),
            opens("more", "rest", "<p>All the rest.</p>"),
        ],
    );
    let all: String = e
        .components
        .iter()
        .map(|c| e.files[&c.file].as_str())
        .collect();
    has(
        &all,
        &["<p>A tool.</p>", "<p>Nothing.</p>", "<p>All the rest.</p>"],
    );
}

#[test]
fn tabs_are_known_by_what_they_do() {
    let page = r#"<main><div class="install"><div class="bar"><button ref="npm" class="on">npm</button><button ref="bun">Bun</button></div>
        <pre ref="one">npm i mochi</pre><pre ref="two" css="display: none" hidden="">bun add mochi</pre></div></main>"#;
    let second = click("bun")
        .sets("bun", "class", "on")
        .sets("npm", "class", "")
        .sets("one", "hidden", "")
        .drops("two", "hidden")
        .ended_by("npm");
    let e = written(page, &[second]);
    let tabs = source(&e, names(&e)[0]);
    has(tabs, &["<TabsRoot", "npm i mochi", "bun add mochi"]);
}

#[test]
fn chips_of_which_one_is_on_are_toggles() {
    let page = r#"<main><div class="chips"><button ref="all" class="on">All</button><button ref="tea">Tea</button><button ref="milk">Milk</button></div>
        <ul><li ref="i1">Green tea</li><li ref="i2">Oat milk</li></ul></main>"#;
    let only = |chip, gone| {
        click(chip)
            .sets(chip, "class", "on")
            .sets("all", "class", "")
            .removes(gone)
            .ended_by("all")
    };
    let e = written(page, &[only("tea", "i2"), only("milk", "i1")]);
    let chips = source(&e, names(&e)[0]);
    has(
        chips,
        &[
            "<ToggleGroup",
            "value !== 'milk' && (",
            "value !== 'tea' && (",
        ],
    );
}

#[test]
fn a_dialog_opens_from_every_button_that_opened_it() {
    let page = r#"<main><p><button ref="join">Join the club</button></p><p>Or <button ref="member">become a member</button></p>
        <div ref="club" role="dialog" aria-label="The club" css="display: none; position: fixed"><p>Welcome</p><button ref="close">Close</button></div></main>"#;
    let opens = |id| click(id).sets("club", "class", "open").ended_by("close");
    let e = written(page, &[opens("join"), opens("member")]);
    let all = names(&e);
    assert_eq!(all.len(), 2, "{all:?}");
    let (first, second) = (source(&e, all[0]), source(&e, all[1]));
    has(
        first,
        &[
            "handle={theClubDialog}",
            "= createDialogHandle()",
            "<p>Welcome</p>",
        ],
    );
    has(second, &["<DialogTrigger", "handle={", "become a member"]);
    has_not(second, &["Welcome", "<DialogRoot"]);
}

#[test]
fn a_window_that_a_backdrop_joins_is_a_dialog() {
    // As Bootstrap does it: the window is in the page, and what lies behind it comes with it.
    let page = r#"<html><body ref="page"><main><button ref="launch">Launch</button>
        <div ref="modal" class="modal fade" css="display: none; position: fixed" box="0 0 1000 800"><div class="body"><h5>A title</h5><p>The words</p><button ref="close" aria-label="Close">x</button></div></div></main></body></html>"#;
    let behind = r#"<div class="backdrop" css="position: fixed" box="0 0 1000 800"></div>"#;
    let opens = click("launch")
        .sets("modal", "class", "modal fade show")
        .sets("modal", "role", "dialog")
        .sets("modal", "aria-modal", "true")
        .adds("page", behind)
        .ended_by("close");
    let e = written(page, &[opens]);
    let dialog = source(&e, "LaunchDialog");
    has(
        dialog,
        &[
            "<DialogBackdrop",
            "className=\"backdrop\"",
            "The words",
            "<DialogClose",
        ],
    );
    // It does not lie over the page while the window is shut.
    let backdrop = &dialog[dialog.find("<DialogBackdrop").unwrap()..];
    let backdrop = &backdrop[..backdrop.find("/>").unwrap()];
    has_not(backdrop, &["hidden={false}"]);
    has(dialog, &["aria-modal"]);
}

#[test]
fn a_tip_and_a_click_go_together() {
    let page = r#"<main><div ref="box"><button ref="who" aria-haspopup="menu" aria-expanded="false">Ada</button></div>
        <div ref="box2"><button ref="mute" aria-pressed="false">Mute</button></div></main>"#;
    let tip = r#"<div role="tooltip" css="position: absolute">Signed in</div>"#;
    let menu = r#"<div role="menu"><button role="menuitem">Profile</button><button role="menuitem">Sign out</button></div>"#;
    let tip2 = r#"<div role="tooltip" css="position: absolute">Turn the sound off</div>"#;
    let e = written(
        page,
        &[
            hover("who").adds("box", tip),
            click("who")
                .sets("who", "aria-expanded", "true")
                .adds("box", menu),
            hover("mute").adds("box2", tip2),
            click("mute").sets("mute", "aria-pressed", "true"),
        ],
    );
    let account = source(&e, "AdaMenu");
    has(
        account,
        &[
            "<TooltipTrigger",
            "render={\n",
            "<MenuTrigger",
            "Signed in",
            "Sign out",
        ],
    );
    assert_eq!(
        account.matches("ref={").count(),
        1,
        "one place for both: {account}"
    );
    let mute = source(&e, "MuteToggle");
    has(mute, &["<TooltipTrigger", "<Toggle", "Turn the sound off"]);
}

#[test]
fn another_button_ends_what_one_started() {
    let page = r#"<main><section ref="card"><p ref="name">Ada</p><button ref="edit">Edit the name</button></section></main>"#;
    let form = r#"<form ref="form"><input aria-label="Name" value="Ada"><button ref="cancel" type="button">Cancel</button></form>"#;
    let edits = click("edit")
        .removes("name")
        .removes("edit")
        .adds("card", form)
        .ended_by("cancel");
    let e = written(page, &[edits]);
    let edit = source(&e, "EditTheNameButton");
    has(
        edit,
        &[
            "(true)}",
            "(false)}",
            "Cancel",
            "Edit the name",
            "<p>Ada</p>",
        ],
    );
}

#[test]
fn a_button_that_only_ticks_boxes_is_left_with_a_reason() {
    let page = r#"<main><button ref="all">Select everything</button><input ref="a" type="checkbox" aria-label="A"><input ref="b" type="checkbox" aria-label="B"></main>"#;
    let e = written(page, &[click("all").ticks("a").ticks("b")]);
    assert!(names(&e).is_empty(), "{:?}", names(&e));
    let why = "it ticks the boxes of the browser's own, which is not written";
    assert!(e.skipped.iter().any(|s| s.reason == why), "{:?}", e.skipped);
}

/// A list box that a button opens.
fn select(options: &str, said: &str) -> Emitted {
    let page = format!(
        r#"<main><div ref="box"><button ref="pick" role="combobox" aria-haspopup="listbox" aria-expanded="false" aria-label="Colour">{said}</button></div></main>"#
    );
    let opens = click("pick").sets("pick", "aria-expanded", "true");
    written(&page, &[opens.adds("box", options)])
}

#[test]
fn options_that_differ_in_their_words_are_data() {
    let e = select(
        r#"<ul role="listbox"><li role="option" aria-selected="false" aria-disabled="true">Choose one</li>
        <li role="option" aria-selected="true"><svg css="display: inline"></svg><span>Red</span></li>
        <li role="option" aria-selected="false"><span>Blue</span></li></ul>"#,
        "<span>Red</span>",
    );
    // The first has no element of its own around its words, so each is written by itself.
    let colour = source(&e, "ColourSelect");
    has(
        colour,
        &[
            "{ value: 'choose-one', label: 'Choose one', disabled: true }",
            "defaultValue=\"red\"",
            "<SelectValue",
        ],
    );
    assert_eq!(
        colour.matches("<SelectItemIndicator").count(),
        3 - 1,
        "{colour}"
    );
    let e = select(
        r#"<ul role="listbox"><li role="option" aria-selected="false" aria-disabled="true" class="o"><span>Choose one</span></li>
        <li role="option" aria-selected="true" class="o on"><svg css="display: inline"></svg><span>Red</span></li>
        <li role="option" aria-selected="false" class="o"><span>Blue</span></li></ul>"#,
        "<span>Red</span>",
    );
    let colour = source(&e, "ColourSelect");
    has(
        colour,
        &[
            "{items.map((item) => (",
            "disabled={item.disabled}",
            "<SelectItemIndicator render={<svg />} />",
            "<span>{item.label}</span>",
            "className=\"o data-selected:on\"",
        ],
    );
}

#[test]
fn several_options_can_be_chosen() {
    let e = select(
        r#"<ul role="listbox" aria-multiselectable="true"><li role="option" aria-selected="true">Red</li><li role="option" aria-selected="false">Green</li><li role="option" aria-selected="true">Blue</li></ul>"#,
        "Red, Blue",
    );
    let colour = source(&e, "ColourSelect");
    has(colour, &["multiple", "defaultValue={['red', 'blue']}"]);
}

#[test]
fn options_in_groups_keep_their_groups() {
    let list = r#"<ul role="listbox" aria-label="Cities"><li role="group" aria-label="Near"><div role="option">Vienna</div><div role="option">Graz</div></li>
        <li role="group" aria-label="Far"><div role="option">Oslo</div><div role="option">Lima</div></li></ul>"#;
    let page = r#"<main><div ref="box"><input ref="city" role="combobox" aria-label="City" aria-expanded="false"><button ref="arrow" aria-label="Open the list"></button></div></main>"#;
    let field = click("city")
        .sets("city", "aria-expanded", "true")
        .adds("box", list)
        .ends("escape");
    let button = click("arrow")
        .sets("city", "aria-expanded", "true")
        .adds("box", list);
    let e = written(page, &[field, button]);
    // The button beside the field is a part of it.
    assert_eq!(names(&e), ["CityCombobox"], "{:?}", e.skipped);
    let city = source(&e, "CityCombobox");
    has(
        city,
        &[
            "const groups = [",
            "label: 'Near',",
            "{ value: 'vienna', label: 'Vienna' },",
            "<ComboboxRoot items={groups}",
            "<ComboboxCollection>",
            "<ComboboxTrigger",
        ],
    );
    // What the button opens is the list of the field, not one more.
    assert!(!city.contains("role=\"listbox\""), "{city}");
    assert_eq!(city.matches("Vienna").count(), 1, "{city}");
}

#[test]
fn a_menu_has_a_choice_for_each_of_its_groups() {
    let page = r#"<main><div ref="box"><button ref="view" aria-haspopup="menu" aria-expanded="false">View</button></div></main>"#;
    let menu = r#"<div role="menu"><div role="group" aria-label="Order"><div role="menuitemradio" aria-checked="true">Newest</div><div role="menuitemradio" aria-checked="false">Oldest</div></div>
        <div role="separator"></div><div role="menuitemradio" aria-checked="false">Rows</div><div role="menuitemradio" aria-checked="true">Tiles</div>
        <div role="separator"></div><div role="menuitemcheckbox" aria-checked="true">Prices</div></div>"#;
    let e = written(
        page,
        &[click("view")
            .sets("view", "aria-expanded", "true")
            .adds("box", menu)],
    );
    let view = source(&e, "ViewMenu");
    assert_eq!(view.matches("<MenuRadioGroup").count(), 2, "{view}");
    has(
        view,
        &[
            "defaultValue=\"newest\"",
            "defaultValue=\"tiles\"",
            "defaultChecked={true}",
        ],
    );
}

#[test]
fn a_control_speaks_for_itself_in_a_form() {
    // As Radix does it: a control of the browser stands beside each, out of sight.
    let hidden = r#"aria-hidden="true" tabindex="-1" css="position: absolute; opacity: 0""#;
    let page = format!(
        r#"<main><form><div ref="box"><button ref="role" type="button" role="combobox" aria-expanded="false" aria-label="Role"><span>Editor</span></button>
        <select {hidden} name="role"><option value="v">Viewer</option><option value="e" selected="">Editor</option></select></div>
        <p><button ref="news" type="button" role="switch" aria-checked="false" aria-label="News"><span></span></button><input {hidden} type="checkbox" name="news" value="yes" required=""></p>
        </form></main>"#
    );
    let list = r#"<div role="listbox"><div role="option" aria-selected="false">Viewer</div><div role="option" aria-selected="true">Editor</div></div>"#;
    let e = written(
        &page,
        &[
            click("role")
                .sets("role", "aria-expanded", "true")
                .adds("box", list),
            click("news").sets("news", "aria-checked", "true"),
        ],
    );
    has(
        source(&e, "RoleSelect"),
        &[
            "name=\"role\"",
            "{ value: 'e', label: 'Editor' }",
            "defaultValue=\"e\"",
        ],
    );
    has(
        source(&e, "NewsSwitch"),
        &["name=\"news\"", "value=\"yes\"", "required"],
    );
    let all: String = e
        .files
        .values()
        .chain([&e.page.as_ref().unwrap().jsx])
        .cloned()
        .collect();
    has_not(&all, &["<select", "type=\"checkbox\""]);
}

#[test]
fn a_component_can_stand_beside_what_another_one_changes() {
    // The switch stands among the elements that the button shows and hides.
    let page = r#"<main><section><button ref="more">Show more</button><p ref="p1">One</p>
        <button ref="news" role="switch" aria-checked="false" aria-label="News"><span></span></button><p ref="p2">Two</p></section></main>"#;
    let e = written(
        page,
        &[
            click("more").removes("p1").removes("p2"),
            click("news").sets("news", "aria-checked", "true"),
        ],
    );
    let more = source(&e, "ShowMoreButton");
    has(more, &["<NewsSwitch />", "import { NewsSwitch }"]);
    assert_eq!(names(&e).len(), 2, "{:?}", names(&e));
    assert!(
        gaps(&e, "ShowMoreButton").is_empty(),
        "{:?}",
        gaps(&e, "ShowMoreButton")
    );
}

#[test]
fn a_tip_is_still_what_describes_its_button() {
    let page = r#"<main><span ref="box"><button ref="iban" aria-describedby="iban-tip">IBAN</button><span id="iban-tip" role="tooltip" css="display: none; position: absolute">The number of an account</span></span></main>"#;
    let e = written(page, &[hover("iban").sets("iban-tip", "class", "on")]);
    let tip = source(&e, names(&e)[0]);
    has(tip, &["aria-describedby=\"iban-tip\"", "id=\"iban-tip\""]);
}

#[test]
fn a_sidebar_that_a_narrow_page_slides_in_stays_a_part_of_the_page() {
    let page = r#"<html><body><div ref="app"><div class="bar"><button ref="menu" class="menu" aria-expanded="false" aria-controls="side-nav">Menu</button></div>
        <aside ref="side" class="side" css="position: fixed" box="0 0 200 800"><nav id="side-nav"><a href="/a">Alpha</a><a href="/b">Beta</a></nav></aside><main><p>Words</p></main></div></body></html>"#;
    let cover = r#"<div class="cover" css="position: fixed; top: 0px; right: 0px; bottom: 0px; left: 0px" box="0 0 400 700"></div>"#;
    let opens = || {
        let did = click("menu").sets("menu", "aria-expanded", "true");
        let did = did.sets("side", "class", "side open");
        did.adds_before("app", "side", cover).ends("escape")
    };
    let e = written(page, &[opens().slides_in("side")]);
    assert_eq!(names(&e), ["Menu"]);
    let menu = source(&e, "Menu");
    has(
        menu,
        &[
            "className=\"cover\"",
            "onClick={() => setActive(false)}",
            "onClick={() => setActive(!active)}",
            "event.key === 'Escape'",
            "removeEventListener",
        ],
    );
    has_not(menu, &["Dialog", "Collapsible"]);
    // It is there for a wide page whatever the button says.
    let all = e.files.values().chain([&e.page.as_ref().unwrap().jsx]);
    let all: String = all.cloned().collect();
    has(&all, &["Alpha", "<aside"]);
    has_not(&all, &["role=\"dialog\""]);
}

#[test]
fn a_drawer_that_no_wide_page_shows_is_a_dialog_however_much_it_holds() {
    let links: String = (0..200)
        .map(|i| format!(r#"<li><a href="/{i}">Page {i}</a></li>"#))
        .collect();
    let page = format!(
        r#"<html><body><div ref="app"><header><button ref="menu" class="menu">Menu</button></header>
        <div ref="side" class="side" css="position: fixed; visibility: hidden" box="-300 0 300 800"><ul>{links}</ul></div><main><p>Words</p></main></div></body></html>"#
    );
    let cover = r#"<div class="cover" css="position: fixed; top: 0px; right: 0px; bottom: 0px; left: 0px" box="0 0 1000 800"></div>"#;
    let opens = click("menu").sets("side", "class", "side open");
    let opens = opens.adds("app", cover).ends("escape");
    let e = written(&page, &[opens.slides_in("side")]);
    let menu = source(&e, names(&e)[0]);
    has(
        menu,
        &[
            "<DialogTrigger",
            "<DialogBackdrop",
            "<DialogPopup",
            "Page 199",
        ],
    );
}
