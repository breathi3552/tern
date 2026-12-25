use std::path::Path;

use stencil_harness::{Session, Viewport};
use stencil_ui::{NodeId, ScrollBlock};
use tern::view::Tern;

fn run(session: &mut Session<Tern>, line: &str) {
	let (reply, _) = session.control(line);
	reply.unwrap_or_else(|err| panic!("{line}: {err}"));
}

fn boot(current: &Path, phone: bool) -> Session<Tern> {
	stencil_platform::set_app_identity(<Tern as stencil_window::App>::identity());
	let args = vec![String::from("--dir"), current.to_string_lossy().into_owned()];
	let mut session = Session::new(args).expect("a GPU and a boot");
	let (width, height) = if phone {
		(390.0, 844.0)
	} else {
		(1200.0, 800.0)
	};
	let viewport = Viewport { width, height, scale: 1.0 };
	session
		.open("global-start-folder", current.to_owned(), viewport, false, "")
		.expect("Tern boots");
	if phone {
		run(&mut session, "phone");
	}
	run(&mut session, "locale en");
	run(&mut session, "ready");
	session
}

fn prefs(session: &mut Session<Tern>) {
	run(session, "prefs general");
	run(session, "wait 500"); // The settings transition must finish before clicking.
}

fn click(session: &mut Session<Tern>, selector: &str, text: Option<&str>) {
	let ui = &mut session.app().ui;
	let node = ui
		.query_all(selector)
		.expect("valid selector")
		.into_iter()
		.find(|&node| text.is_none_or(|text| ui.text_content(node) == text))
		.unwrap_or_else(|| panic!("missing {selector} {text:?}"));
	click_node(session, node);
}

fn click_node(session: &mut Session<Tern>, node: NodeId) {
	let ui = &mut session.app().ui;
	ui.scroll_into_view(node, ScrollBlock::Nearest);
	let at = ui.rect(node).raw().center();
	run(session, &format!("click {} {}", at.x, at.y));
}

fn path_text(path: &Path) -> String {
	path.to_string_lossy().replace('\\', "/")
}

fn choose_policy(session: &mut Session<Tern>, choice: &str) {
	click(session, "[aria-label='New tabs start in'] [role=radio]", Some(choice));
}

fn expect_new_tab_in(session: &mut Session<Tern>, expected: &Path) {
	run(session, "prefs close");
	run(session, "tab new");
	expect_focused_dir(session, expected);
}

fn expect_focused_dir(session: &mut Session<Tern>, expected: &Path) {
	run(session, "ready");
	let dir = &session
		.app()
		.session
		.focused()
		.expect("new terminal pane")
		.dir
		.path;
	assert_eq!(dir.canonicalize().expect("terminal folder"), expected.canonicalize().unwrap());
}

#[test]
fn desktop_global_start_folder_changes_start_folder_tabs_but_not_inherited_tabs() {
	let root = tempfile::tempdir().expect("test folders");
	let current = root.path().join("current");
	let start = root.path().join("start folder");
	for dir in [&current, &start] {
		std::fs::create_dir(dir).expect("test folder");
	}
	let mut session = boot(&current, false);
	prefs(&mut session);
	choose_policy(&mut session, "Start folder");
	click(&mut session, ".pp-field input", None);
	run(&mut session, &format!("type {:?}", path_text(&start)));
	run(&mut session, "wait 500"); // The path field saves on idle.
	expect_new_tab_in(&mut session, &start);

	run(&mut session, "tab 1");
	prefs(&mut session);
	choose_policy(&mut session, "Current directory");
	expect_new_tab_in(&mut session, &current);
}

#[test]
fn a_session_override_changes_both_new_tab_actions_until_cleared() {
	let root = tempfile::tempdir().unwrap();
	let start = root.path().join("project folder");
	std::fs::create_dir(&start).unwrap();
	let mut session = boot(root.path(), false);
	prefs(&mut session);
	choose_policy(&mut session, "Start folder");
	run(&mut session, "prefs close");
	let edit = |session: &mut Session<Tern>| {
		run(session, "palette \"Set session start folder\"");
		run(session, "key Enter");
		run(session, "wait 300");
		run(session, "key Meta+a");
	};
	edit(&mut session);
	let partial = path_text(&root.path().join("proj"));
	run(&mut session, &format!("type {partial:?}"));
	run(&mut session, "expect-node \".tn-session-start-folder .pp-item\"");
	run(&mut session, "key Down");
	run(&mut session, "key Enter");
	run(&mut session, "expect-node \".tn-session-start-folder:not(.closing) input:focus\"");
	run(&mut session, "key Enter");
	expect_focused_dir(&mut session, root.path());
	run(&mut session, "click .tb-add");
	expect_focused_dir(&mut session, &start);

	// Inherit neither the last tab's directory nor the canceled edit.
	run(&mut session, "tab 1");
	edit(&mut session);
	run(&mut session, "key Backspace");
	run(&mut session, "key Escape");
	let shortcut = if cfg!(target_os = "macos") {
		"Meta+t"
	} else {
		"Meta+Shift+t"
	};
	run(&mut session, &format!("key {shortcut}"));
	expect_focused_dir(&mut session, &start);

	edit(&mut session);
	run(&mut session, "key Backspace");
	run(&mut session, "key Enter");
	run(&mut session, "click .tb-add");
	expect_focused_dir(&mut session, root.path());
}

const ACTIVE_SESSION_HEAD: &str = ".tn-vt .g-sp-cur .nav-head";
const INACTIVE_SESSION_HEAD: &str = ".tn-vt .g-sp .nav-head";
const SET_SESSION_FOLDER: &str = "Set session start folder…";

fn choose_sidebar_action(session: &mut Session<Tern>, head: &str, action: &str) {
	run(session, &format!("click {head:?} right"));
	run(session, "ready");
	let ui = &session.app().ui;
	let items = ui
		.query_all("[role=menu]:not(.closing) > [role=menuitem]")
		.unwrap();
	let row_for = |id| {
		let markers = ui
			.query_all(&format!("[role=menu]:not(.closing) [data-command='{id}']"))
			.unwrap();
		let [marker] = markers.as_slice() else {
			panic!("expected one sidebar action {id}")
		};
		ui.ancestors(*marker)
			.find_map(|row| items.iter().position(|&item| item == row))
			.expect("command menu row")
	};
	let at = row_for(action);
	if action == "set_session_start_folder" {
		assert_eq!(row_for("rename_session") + 1, at);
	}
	click_node(session, items[at]);
}

fn open_sidebar_folder(session: &mut Session<Tern>, head: &str, name: &str, value: &str) {
	choose_sidebar_action(session, head, "set_session_start_folder");
	expect_folder_editor(session, name, value);
}

#[track_caller]
fn expect_folder_editor(session: &mut Session<Tern>, name: &str, value: &str) {
	let ui = &session.app().ui;
	let editor = ".tn-session-start-folder:not(.closing)";
	let captions = ui.query_all(&format!("{editor} .pp-caption")).unwrap();
	assert_eq!(captions.len(), 1, "one editor for {name}, reading {value:?}");
	let caption = captions[0];
	let input = ui.query_all(&format!("{editor} input")).unwrap()[0];
	assert_eq!(ui.text_content(caption), name);
	assert_eq!(ui.focused(), Some(input), "the directory field takes keyboard focus");
	assert_eq!(ui.input_value(input), value, "the editor reads this session's override");
}

fn replace_folder_draft(session: &mut Session<Tern>, path: &str) {
	// Meta is the harness's shortcut modifier: Cmd on Apple, Ctrl on PCs.
	run(session, "key Meta+a");
	run(session, &format!("type {path:?}"));
}

#[test]
fn inactive_sidebar_session_edits_and_launches_use_the_row_target() {
	let root = tempfile::tempdir().unwrap();
	let active_dir = root.path().join("active project");
	let inactive_dir = root.path().join("website project");
	for dir in [&active_dir, &inactive_dir] {
		std::fs::create_dir(dir).unwrap();
	}
	let active_path = path_text(&active_dir);
	let inactive_path = path_text(&inactive_dir);
	let mut session = boot(root.path(), false);
	prefs(&mut session);
	choose_policy(&mut session, "Start folder");
	run(&mut session, "prefs close");
	run(&mut session, "tabs vertical");
	run(&mut session, "session rename primary");
	open_sidebar_folder(&mut session, ACTIVE_SESSION_HEAD, "primary", "");
	replace_folder_draft(&mut session, &active_path);
	run(&mut session, "key Enter");

	let primary = session.app().session.space;
	run(&mut session, "session new website");
	let website = session.app().session.space;
	run(&mut session, "session switch primary");
	let primary_pane = session
		.app()
		.session
		.focus_id()
		.expect("the primary terminal");
	let primary_focus = session.app().ui.focused();
	let assert_primary = |session: &mut Session<Tern>| {
		let s = &session.app().session;
		assert_eq!(s.space, primary, "editing a background session must not switch to it");
		assert_eq!(s.focus_id(), Some(primary_pane), "the primary pane stays selected");
	};
	open_sidebar_folder(&mut session, INACTIVE_SESSION_HEAD, "website", "");
	assert_primary(&mut session);
	replace_folder_draft(&mut session, &inactive_path);
	// Apply a rename from outside the editor while the draft is still open.
	let app = session.app();
	app.session.rename_space(website, "storefront".into());
	app.render();
	run(&mut session, "key Enter");
	assert_primary(&mut session);
	assert_eq!(session.app().ui.focused(), primary_focus);

	open_sidebar_folder(&mut session, INACTIVE_SESSION_HEAD, "storefront", &inactive_path);
	replace_folder_draft(&mut session, &active_path);
	run(&mut session, "key Escape");
	assert_primary(&mut session);
	assert_eq!(session.app().ui.focused(), primary_focus);

	for expected in [inactive_dir.as_path(), root.path()] {
		run(&mut session, &format!("hover {INACTIVE_SESSION_HEAD:?}"));
		run(&mut session, &format!("click \"{INACTIVE_SESSION_HEAD} [aria-label='New tab']\""));
		assert_eq!(session.app().session.space, website, "the plus opens a tab in its row");
		expect_focused_dir(&mut session, expected);
		run(&mut session, "session switch primary");

		choose_sidebar_action(&mut session, INACTIVE_SESSION_HEAD, "new_tab");
		assert_eq!(session.app().session.space, website, "the menu opens a tab in its row");
		expect_focused_dir(&mut session, expected);
		run(&mut session, "session switch primary");

		if expected == inactive_dir {
			open_sidebar_folder(&mut session, INACTIVE_SESSION_HEAD, "storefront", &inactive_path);
			run(&mut session, "key Meta+a");
			run(&mut session, "key Backspace");
			run(&mut session, "key Enter");
			assert_primary(&mut session);
		}
	}

	open_sidebar_folder(&mut session, INACTIVE_SESSION_HEAD, "storefront", "");
	replace_folder_draft(&mut session, &inactive_path);
	// A lifecycle update can replace the session without interacting with the
	// editor.
	let app = session.app();
	app.session.close_space(website);
	app.session.new_space(Some("storefront".into()));
	app.session.switch_space(primary);
	app.render();
	const ERROR_ALERT: &str = ".toast.err[role=alert]";
	let before = app.ui.query_all(ERROR_ALERT).unwrap();
	run(&mut session, "key Enter");
	assert_primary(&mut session);
	let ui = &session.app().ui;
	assert!(
		ui.query_all(ERROR_ALERT)
			.unwrap()
			.into_iter()
			.any(|node| !before.contains(&node)),
		"a stale edit must report failure rather than saving to the replacement",
	);
	open_sidebar_folder(&mut session, INACTIVE_SESSION_HEAD, "storefront", "");
	run(&mut session, "key Escape");
	open_sidebar_folder(&mut session, ACTIVE_SESSION_HEAD, "primary", &active_path);
	run(&mut session, "key Escape");
}

#[test]
fn switcher_folder_actions_edit_the_selected_session_without_activating_it() {
	const TARGET: &str = "Website release workspace";
	const ROW: &str = ".tn-pl-item[aria-selected=true]";
	const RENAME: &str = ".tn-rename:not(.tn-session-start-folder):not(.closing) input";
	const FOLDER: &str = ".tn-session-start-folder:not(.closing)";
	let root = tempfile::tempdir().unwrap();
	let target_dir = root.path().join("website project");
	std::fs::create_dir(&target_dir).unwrap();
	let target_path = path_text(&target_dir);
	let mut session = boot(root.path(), false);
	prefs(&mut session);
	choose_policy(&mut session, "Start folder");
	run(&mut session, "prefs close");
	run(&mut session, "session rename primary");
	let primary = session.app().session.space;
	let primary_pane = session.app().session.focus_id();
	run(&mut session, &format!("session new {TARGET:?}"));
	let target = session.app().session.space;
	run(&mut session, "session switch primary");

	let assert_selected = |session: &mut Session<Tern>, query_focus: Option<NodeId>| {
		let app = session.app();
		assert_eq!(app.session.space, primary, "editing never activates the selected session");
		assert_eq!(app.session.focus_id(), primary_pane);
		assert_eq!(app.ui.focused(), query_focus, "keyboard focus returns to the palette query");
		assert_eq!(
			app.ui
				.input_value(query_focus.expect("the palette query has focus")),
			TARGET
		);
		let label = app.ui.query_all(&format!("{ROW} .ck-label")).unwrap()[0];
		assert!(app.ui.text_content(label).starts_with(TARGET), "the same session stays selected");
		assert!(app.ui.query_all(FOLDER).unwrap().is_empty());
	};
	let click_folder = |session: &mut Session<Tern>| {
		// Click the final row position, not the palette's entry transform.
		run(session, "wait 300");
		click(session, &format!("{ROW} [aria-label='{SET_SESSION_FOLDER}']"), None);
	};

	run(&mut session, "sessions");
	run(&mut session, &format!("type {TARGET:?}"));
	let query_focus = session.app().ui.focused();
	assert_selected(&mut session, query_focus);
	run(&mut session, "key F2");
	let rename = session.app().ui.query_all(RENAME).unwrap()[0];
	run(&mut session, "key F3");
	assert_eq!(session.app().ui.focused(), Some(rename), "F3 leaves the rename field alone");
	assert!(session.app().ui.query_all(FOLDER).unwrap().is_empty());
	run(&mut session, "key Escape");
	assert_selected(&mut session, query_focus);

	run(&mut session, "key F3");
	expect_folder_editor(&mut session, TARGET, "");
	replace_folder_draft(&mut session, &target_path);
	run(&mut session, "key Enter");
	assert_selected(&mut session, query_focus);
	click_folder(&mut session);
	expect_folder_editor(&mut session, TARGET, &target_path);
	run(&mut session, "key Meta+a");
	run(&mut session, "key Backspace");
	run(&mut session, "key Escape");
	assert_selected(&mut session, query_focus);
	run(&mut session, "key Enter");
	assert_eq!(session.app().session.space, target);
	run(&mut session, "tab new");
	expect_focused_dir(&mut session, &target_dir);

	run(&mut session, "session switch primary");
	run(&mut session, &format!("palette {TARGET:?}"));
	let query_focus = session.app().ui.focused();
	assert_selected(&mut session, query_focus);
	click_folder(&mut session);
	expect_folder_editor(&mut session, TARGET, &target_path);
	run(&mut session, "key Meta+a");
	run(&mut session, "key Backspace");
	run(&mut session, "key Enter");
	assert_selected(&mut session, query_focus);
	run(&mut session, "wait 300"); // Let the previous popover finish dismissing.
	run(&mut session, "key F3");
	expect_folder_editor(&mut session, TARGET, "");
	run(&mut session, "key Escape");
	assert_selected(&mut session, query_focus);
	run(&mut session, "key Enter");
	assert_eq!(session.app().session.space, target);
	run(&mut session, "tab new");
	expect_focused_dir(&mut session, root.path());

	run(&mut session, "sessions");
	run(&mut session, "type \"primary\"");
	run(&mut session, "key F3");
	expect_folder_editor(&mut session, "primary", "");
	run(&mut session, "key Escape");
	run(&mut session, "key Escape");
	for (query, has_selection) in [("> New tab", true), ("> not-a-real-command-qzx", false)] {
		run(&mut session, &format!("palette {query:?}"));
		let query_focus = session.app().ui.focused();
		assert_eq!(!session.app().ui.query_all(ROW).unwrap().is_empty(), has_selection);
		run(&mut session, "key F3");
		assert_eq!(session.app().ui.focused(), query_focus);
		assert!(session.app().ui.query_all(FOLDER).unwrap().is_empty());
		run(&mut session, "key Escape");
	}

	// F3 is Find Next on PCs; Apple has a different find shortcut.
	if !cfg!(target_os = "macos") {
		run(&mut session, "ready");
		run(&mut session, r#"run "echo f3needle f3needle f3needle" done"#);
		run(&mut session, "find f3needle");
		// The terminal owns Find Next; the query field keeps its editing keys.
		run(&mut session, "click .tn-pane.on");
		let (_, hits, current, _) = tern::view::find::state(session.app()).unwrap();
		assert!(hits >= 2);
		let current = current.expect("a current search match");
		run(&mut session, "key F3");
		let (_, _, next, _) = tern::view::find::state(session.app()).unwrap();
		assert_ne!(next.expect("F3 keeps a current match"), current);
	}
}

#[test]
fn desktop_stacked_settings_keep_path_and_shell_suggestions_after_language_switch() {
	let root = tempfile::tempdir().expect("test folders");
	let current = root.path().join("current");
	let first = root.path().join("start one");
	let second = root.path().join("start two");
	for dir in [&current, &first, &second] {
		std::fs::create_dir(dir).expect("test folder");
	}
	let shell = std::fs::read_to_string("/etc/shells")
		.ok()
		.and_then(|list| {
			list
				.lines()
				.map(str::trim)
				.find(|line| !line.is_empty() && !line.starts_with('#'))
				.map(str::to_owned)
		});

	let mut session = boot(&current, true);
	prefs(&mut session);
	choose_policy(&mut session, "Start folder");
	run(&mut session, "prefs close");

	for (locale, label, prefix, chosen) in [
		("en", "Global start folder", "start o", &first),
		("fr", "Dossier de départ global", "start t", &second),
	] {
		run(&mut session, &format!("locale {locale}"));
		if let Some(shell) = &shell {
			prefs(&mut session);
			click(&mut session, ".pf-row[aria-label^='Shell']", None);
			run(&mut session, "wait 500");
			let ui = &session.app().ui;
			assert!(
				ui.query_all(".pf-edit .pf-pick-s")
					.unwrap()
					.into_iter()
					.any(|row| ui.text_content(row) == shell.as_str()),
				"Shell suggestions in {locale}"
			);
			run(&mut session, "prefs close");
		}
		prefs(&mut session);
		click(&mut session, &format!(".pf-row[aria-label^='{label}']"), None);
		run(&mut session, "wait 500");
		run(&mut session, "click .pf-edit .pf-in");
		run(&mut session, "key Meta+a");
		run(&mut session, &format!("type {:?}", path_text(&root.path().join(prefix))));
		click(&mut session, ".pf-edit .pf-pick-s", Some(&path_text(chosen)));
		expect_new_tab_in(&mut session, chosen);
	}

	run(&mut session, "locale en");
	run(&mut session, "tab 1");
	prefs(&mut session);
	choose_policy(&mut session, "Current directory");
	expect_new_tab_in(&mut session, &current);
}

const PHONE_FOLDER_ACTION: &str = "[data-key='set-session-start-folder']";
const PHONE_FOLDER_INPUT: &str = "#tn-ph-session-folder-input";
const PHONE_FOLDER_DONE: &str = "#tn-ph-session-folder-done";
const PHONE_FOLDER_SUGGESTION: &str = ".ph-session-folder-suggestion";

const PHONE_NEW: &str = "#tn-ph-tools .ph-add";
const PHONE_TERMINAL: &str = ".pn-new .ps-tile[data-key='terminal']";
const PHONE_NEW_FOLDER: &str = ".pn-new .pn-dir";

#[track_caller]
fn tap_phone(session: &mut Session<Tern>, selector: &str, text: Option<&str>) {
	// Drawer and sheet springs run on the harness clock. Tap as soon as the
	// real control can receive the touch, including during a keyboard resize.
	for _ in 0..=20 {
		let ui = &session.app().ui;
		let at = ui
			.query_all(selector)
			.expect("valid selector")
			.into_iter()
			.filter(|&node| text.is_none_or(|text| ui.text_content(node) == text))
			.find_map(|node| {
				let at = ui.rect_now(node).raw().center();
				ui.hit_test(at.x, at.y)
					.is_some_and(|hit| ui.inclusive_ancestors(hit).any(|el| el == node))
					.then_some(at)
			});
		if let Some(at) = at {
			run(session, &format!("touch tap 1 {} {}", at.x, at.y));
			return;
		}
		run(session, "wait 50");
	}
	panic!("could not tap {selector} {text:?}");
}

fn open_phone_folder(session: &mut Session<Tern>, label: &str) {
	tap_phone(session, ".ph-menu", None);
	tap_phone(session, ".dw-space:not(.on) .dw-smore", None);
	tap_phone(session, PHONE_FOLDER_ACTION, Some(label));
	let ui = &session.app().ui;
	let input = ui
		.get_element_by_id("tn-ph-session-folder-input")
		.expect("folder input");
	assert_ne!(ui.focused(), Some(input), "opening the editor must not summon the keyboard");
}

#[track_caller]
fn expect_phone_folder(session: &mut Session<Tern>, value: &str) {
	let ui = &session.app().ui;
	let title = ui.query_all("#ps-title").unwrap()[0];
	let input = ui.query_all(PHONE_FOLDER_INPUT).unwrap()[0];
	assert_eq!(ui.text_content(title), "Website");
	assert_eq!(ui.input_value(input), value);
}

fn type_phone_folder(session: &mut Session<Tern>, from: &str, to: &str) {
	tap_phone(session, PHONE_FOLDER_INPUT, None);
	run(session, &format!("select-text 0 {}", from.len()));
	run(session, &format!("commit {to:?}"));
}

#[test]
fn phone_edits_a_background_sessions_start_folder_without_activating_it() {
	let root = tempfile::tempdir().expect("test folders");
	let current = root.path().join("current");
	let website = root.path().join("website source");
	let archive = root.path().join("website archive");
	let global = root.path().join("global now");
	for dir in [&current, &website, &archive, &global] {
		std::fs::create_dir(dir).expect("test folder");
	}
	let website_path = path_text(&website);
	let archive_path = path_text(&archive);
	let global_path = path_text(&global);
	let prefix = path_text(&root.path().join("website "));
	let mut session = boot(&current, false);
	prefs(&mut session);
	click(&mut session, ".pp-field input", None);
	run(&mut session, &format!("type {global_path:?}"));
	run(&mut session, "wait 500");
	run(&mut session, "prefs close");
	run(&mut session, "size 390 844 1");
	run(&mut session, "phone");
	run(&mut session, "home-indicator 34");
	prefs(&mut session);
	choose_policy(&mut session, "Start folder");
	run(&mut session, "prefs close");
	tap_phone(&mut session, PHONE_NEW, None);
	let shown = &session.app().ui;
	let label = shown.query_all(".pn-new .pn-dl").unwrap()[0];
	assert_eq!(shown.text_content(label), tern::session::display_path(&current));
	tap_phone(&mut session, PHONE_TERMINAL, None);
	expect_focused_dir(&mut session, &global);
	run(&mut session, "session rename API");
	let foreground = session.app().session.space;
	let foreground_pane = session.app().session.focus_id();
	run(&mut session, "session new Website");
	let target = session.app().session.space;
	run(&mut session, "session switch API");

	open_phone_folder(&mut session, SET_SESSION_FOLDER);
	expect_phone_folder(&mut session, "");
	tap_phone(&mut session, PHONE_FOLDER_INPUT, None);
	run(&mut session, "home-indicator 0");
	run(&mut session, "size 390 470 1");
	run(&mut session, &format!("commit {prefix:?}"));
	{
		let ui = &session.app().ui;
		let suggestions = ui.query_all(PHONE_FOLDER_SUGGESTION).unwrap();
		assert!(
			suggestions
				.iter()
				.any(|&row| ui.text_content(row) == website_path)
		);
		assert!(
			suggestions
				.iter()
				.any(|&row| ui.text_content(row) == archive_path)
		);
	}
	run(&mut session, r#"commit "s""#);
	{
		let ui = &session.app().ui;
		assert!(
			ui.query_all(PHONE_FOLDER_SUGGESTION)
				.unwrap()
				.into_iter()
				.all(|row| ui.text_content(row) != archive_path),
			"the typed prefix narrows suggestions"
		);
	}
	tap_phone(&mut session, PHONE_FOLDER_SUGGESTION, Some(&website_path));
	expect_phone_folder(&mut session, &website_path);
	tap_phone(&mut session, PHONE_FOLDER_DONE, Some("Done"));
	assert_eq!(session.app().session.space, foreground);
	assert_eq!(session.app().session.focus_id(), foreground_pane);
	run(&mut session, "size 390 844 1");
	run(&mut session, "home-indicator 34");

	let action_fr = "Définir le dossier de démarrage de la session…";
	run(&mut session, "locale fr");
	open_phone_folder(&mut session, action_fr);
	expect_phone_folder(&mut session, &website_path);
	type_phone_folder(&mut session, &website_path, &format!("{prefix}a"));
	tap_phone(&mut session, PHONE_FOLDER_SUGGESTION, Some(&archive_path));
	expect_phone_folder(&mut session, &archive_path);
	tap_phone(&mut session, "#ps-back", None);
	tap_phone(&mut session, PHONE_FOLDER_ACTION, Some(action_fr));
	expect_phone_folder(&mut session, &website_path);
	assert_eq!(session.app().session.space, foreground);
	tap_phone(&mut session, PHONE_FOLDER_DONE, Some("Terminer"));

	// Choosing the displayed folder explicitly wins even when it is also
	// the host default; neither that choice nor the session override applies
	// to a split in the resulting tab.
	run(&mut session, "session switch Website");
	tap_phone(&mut session, PHONE_NEW, None);
	tap_phone(&mut session, PHONE_NEW_FOLDER, None);
	tap_phone(&mut session, ".pn-new .ps-row:has(.ps-val)", None);
	tap_phone(&mut session, PHONE_TERMINAL, None);
	expect_focused_dir(&mut session, &global);
	let tabs = session.app().session.space_tabs(target).len();
	tap_phone(&mut session, PHONE_NEW, None);
	tap_phone(&mut session, ".pn-new .pn-place", None);
	tap_phone(&mut session, PHONE_TERMINAL, None);
	expect_focused_dir(&mut session, &global);
	assert_eq!(session.app().session.space_tabs(target).len(), tabs);

	// Reopening the sheet uses the override again, just like the drawer.
	tap_phone(&mut session, PHONE_NEW, None);
	tap_phone(&mut session, PHONE_TERMINAL, None);
	expect_focused_dir(&mut session, &website);
	run(&mut session, "session switch API");
	tap_phone(&mut session, ".ph-menu", None);
	tap_phone(&mut session, ".dw-space:not(.on) .dw-sadd", None);
	expect_focused_dir(&mut session, &website);
	assert_eq!(session.app().session.space, target);

	run(&mut session, "locale en");
	run(&mut session, "session switch API");

	open_phone_folder(&mut session, SET_SESSION_FOLDER);
	expect_phone_folder(&mut session, &website_path);
	type_phone_folder(&mut session, &website_path, "   ");
	tap_phone(&mut session, PHONE_FOLDER_DONE, Some("Done"));
	assert_eq!(session.app().session.space, foreground);
	open_phone_folder(&mut session, SET_SESSION_FOLDER);
	expect_phone_folder(&mut session, "");
	tap_phone(&mut session, PHONE_FOLDER_DONE, Some("Done"));
	tap_phone(&mut session, ".ph-menu", None);
	tap_phone(&mut session, ".dw-space:not(.on) .dw-sadd", None);
	expect_focused_dir(&mut session, &global);
	assert_eq!(session.app().session.space, target);
}

#[test]
fn phone_remote_session_folder_edits_and_launches_on_the_target_host() {
	use tern::session::hosts::{LOCAL, host_of};

	let root = tempfile::tempdir().expect("loopback folders");
	let current = root.path().join("current");
	let project = root.path().join("project source");
	let archive = root.path().join("project archive");
	for dir in [&current, &project, &archive] {
		std::fs::create_dir(dir).expect("test folder");
	}
	std::fs::write(root.path().join("project notes"), "").expect("a file, not a suggestion");
	std::fs::write(project.join(".tern-cwd-marker"), "").expect("marker only the project contains");
	let prefix = path_text(&root.path().join("project "));
	let project_path = path_text(&project);
	let archive_path = path_text(&archive);
	let mut session = boot(&current, true);
	run(&mut session, "home-indicator 34");
	prefs(&mut session);
	choose_policy(&mut session, "Start folder");
	run(&mut session, "prefs close");
	run(&mut session, "remote loopback tester@folder-box");
	let host = session.app().session.current_host();
	assert_ne!(host, LOCAL);
	run(&mut session, "session rename API");
	let foreground = session.app().session.space;
	let foreground_pane = session.app().session.focus_id();
	run(&mut session, "session new Website");
	let target = session.app().session.space;
	run(&mut session, "session switch API");

	let expect_foreground = |session: &mut Session<Tern>| {
		let s = &session.app().session;
		assert_eq!((s.space, s.focus_id()), (foreground, foreground_pane));
	};
	let pick = |session: &mut Session<Tern>, expected: &[&str], path: &str| {
		// A remote listing wakes the harness; a virtual delay alone need not
		// give the daemon a chance to reply.
		run(session, &format!("expect-node {PHONE_FOLDER_SUGGESTION}"));
		let ui = &session.app().ui;
		let mut rows: Vec<_> = ui
			.query_all(PHONE_FOLDER_SUGGESTION)
			.unwrap()
			.into_iter()
			.map(|row| ui.text_content(row))
			.collect();
		rows.sort_unstable();
		assert_eq!(rows, expected);
		tap_phone(session, PHONE_FOLDER_SUGGESTION, Some(path));
		expect_phone_folder(session, path);
	};
	let done = |session: &mut Session<Tern>, label| {
		// The incoming listing changes the sheet's height and moves Done.
		run(session, "wait 500");
		tap_phone(session, PHONE_FOLDER_DONE, Some(label));
		// The sheet closes on the daemon's acknowledgment. Pump actual wakes
		// until then, independent of how fast virtual animation frames render.
		let deadline = std::time::Instant::now() + <Tern as stencil_harness::Harness>::TIMEOUT;
		while tern::view::phone_sheet::is_open(session.app()) {
			assert!(std::time::Instant::now() < deadline, "{label} left the editor open");
			session.idle();
			std::thread::sleep(std::time::Duration::from_millis(10));
		}
		expect_foreground(session);
	};
	let launch = |session: &mut Session<Tern>, expected: &Path| {
		tap_phone(session, ".ph-menu", None);
		tap_phone(session, ".dw-space:not(.on) .dw-sadd", None);
		expect_focused_dir(session, expected);
		let s = &session.app().session;
		assert_eq!(s.space, target);
		assert_eq!(host_of(s.focus_id().expect("remote shell")), host);
	};

	const FRENCH_ACTION: &str = "Définir le dossier de démarrage de la session…";
	run(&mut session, "locale fr");
	open_phone_folder(&mut session, FRENCH_ACTION);
	expect_phone_folder(&mut session, "");
	type_phone_folder(&mut session, "", &prefix);
	pick(&mut session, &[&archive_path, &project_path], &archive_path);
	tap_phone(&mut session, "#ps-back", None);
	tap_phone(&mut session, PHONE_FOLDER_ACTION, Some(FRENCH_ACTION));
	expect_phone_folder(&mut session, "");
	expect_foreground(&mut session);

	type_phone_folder(&mut session, "", &format!("{prefix}s"));
	pick(&mut session, &[&project_path], &project_path);
	done(&mut session, "Terminer");
	launch(&mut session, &project);
	// Check what a program in the new remote shell can open relative to
	// its cwd, not only the path displayed by the client.
	let probe = if cfg!(windows) {
		"if (Test-Path -LiteralPath .tern-cwd-marker) { 'tern-cwd:' + 'ok' }"
	} else {
		"test -f .tern-cwd-marker && echo tern-cwd:'ok'"
	};
	run(&mut session, &format!("run {probe:?} done"));
	run(&mut session, "expect tern-cwd:ok");
	run(&mut session, "session switch API");
	run(&mut session, "locale en");

	open_phone_folder(&mut session, SET_SESSION_FOLDER);
	expect_phone_folder(&mut session, &project_path);
	type_phone_folder(&mut session, &project_path, &format!("{prefix}a"));
	pick(&mut session, &[&archive_path], &archive_path);
	// The scenario changes the link status without tearing down the daemon,
	// so opening the editor again can verify the refused save never landed.
	run(&mut session, "remote state folder-box failed The connection went away");
	run(&mut session, "expect-node \"#tn-ph-session-folder .ps-note\"");
	assert!(
		session
			.app()
			.ui
			.query_all(PHONE_FOLDER_SUGGESTION)
			.unwrap()
			.is_empty(),
		"an offline host must not show even the candidates that exist on this loopback client"
	);
	tap_phone(&mut session, PHONE_FOLDER_DONE, Some("Done"));
	run(&mut session, "expect-node \"#tn-ph-session-folder [role=alert]\"");
	expect_phone_folder(&mut session, &archive_path);
	expect_foreground(&mut session);

	tap_phone(&mut session, "#ps-back", None);
	run(&mut session, "remote state folder-box connected");
	tap_phone(&mut session, PHONE_FOLDER_ACTION, Some(SET_SESSION_FOLDER));
	expect_phone_folder(&mut session, &project_path);
	type_phone_folder(&mut session, &project_path, "   ");
	done(&mut session, "Done");
	// The loopback daemon reads this machine's host default; the window's
	// initial directory and the Session override are both elsewhere.
	launch(&mut session, &tern::settings::Settings::load().start_folder_dir());
	run(&mut session, "session switch API");
	open_phone_folder(&mut session, SET_SESSION_FOLDER);
	expect_phone_folder(&mut session, "");
	expect_foreground(&mut session);

	// The loopback daemon interprets the expression using its native separators.
	// In particular, Unix looks up the literal name beginning with `~\`.
	let home = tern::session::home_dir();
	let dir = tempfile::Builder::new()
		.prefix(if cfg!(windows) {
			"tern-start-folder-"
		} else {
			r"~\tern-start-folder-"
		})
		.tempdir_in(&home)
		.expect("an isolated directory in the daemon's home");
	let name = dir.path().file_name().unwrap().to_str().unwrap();
	let expression = if cfg!(windows) {
		format!(r"~\{name}")
	} else {
		name.to_owned()
	};
	type_phone_folder(&mut session, "", &expression);
	done(&mut session, "Done");
	launch(&mut session, dir.path());
}

#[test]
fn phone_new_tab_ignores_a_session_deleted_after_clicking() {
	let root = tempfile::tempdir().expect("test folder");
	let mut session = boot(root.path(), true);
	let original = session.app().session.space;
	for drawer in [true, false] {
		let target = session
			.app()
			.session
			.new_space(Some(String::from("Website")));
		session.app().render();
		let button = if drawer {
			tap_phone(&mut session, ".ph-menu", None);
			".dw-space.on .dw-sadd"
		} else {
			tap_phone(&mut session, PHONE_NEW, None);
			PHONE_TERMINAL
		};
		run(&mut session, "wait 500");
		let app = session.app();
		let button = app.ui.query_all(button).unwrap()[0];
		// Queue the real action, then remove its target before it is handled.
		assert!(app.ui.click(button));
		app.session.switch_space(original);
		app.session.close_space(target);
		let replacement = app.session.new_space(Some(String::from("Website")));
		run(&mut session, "wait 1");
		assert_eq!(session.app().session.space, replacement);
		assert_eq!(session.app().session.space_tabs(replacement).len(), 1);
		if drawer {
			tap_phone(&mut session, ".dw-space.on .dw-sadd", None);
		} else {
			tap_phone(&mut session, PHONE_NEW, None);
			tap_phone(&mut session, PHONE_TERMINAL, None);
		}
		assert_eq!(session.app().session.space_tabs(replacement).len(), 2);
		session.app().session.switch_space(original);
		session.app().session.close_space(replacement);
		session.app().render();
	}
}
