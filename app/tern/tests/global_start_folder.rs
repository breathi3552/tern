use std::path::{Path, PathBuf};

use stencil_harness::{Session, Viewport};
use tern::{
	settings::{NewBlocks, TabDir},
	view::{Tern, commands::Command},
};

const DESKTOP_FOLDER_INPUT: &str = ".tn-session-start-folder:not(.closing) input";
const INACTIVE_SESSION_HEAD: &str = ".tn-vt .g-sp .nav-head";
const SELECTED_ROW: &str = ".tn-pl-item[aria-selected=true]";
const PHONE_MENU: &str = ".ph-menu";
const PHONE_FOLDER_ACTION: &str = "[data-key='set-session-start-folder']";
const PHONE_FOLDER_INPUT: &str = "#tn-ph-session-folder-input";
const PHONE_FOLDER_DONE: &str = "#tn-ph-session-folder-done";
const PHONE_FOLDER_SUGGESTION: &str = ".ph-session-folder-suggestion";
const PHONE_INACTIVE_ADD: &str = ".dw-space:not(.on) .dw-sadd";
const PHONE_NEW: &str = "#tn-ph-tools .ph-add";
const PHONE_TERMINAL: &str = ".pn-new .ps-tile[data-key='terminal']";
const STALE_EDIT_ALERT: &str = ".toast.err[role=alert]";

#[track_caller]
fn run(session: &mut Session<Tern>, line: &str) {
	let (reply, _) = session.control(line);
	reply.unwrap_or_else(|err| panic!("{line}: {err}"));
}

fn boot(current: &Path, phone: bool) -> Session<Tern> {
	stencil_platform::set_app_identity(<Tern as stencil_window::App>::identity());
	let args = vec![String::from("--dir"), current.to_string_lossy().into_owned()];
	let mut session = Session::<Tern>::new(args).expect("a GPU and a boot");
	let (width, height) = if phone {
		(390.0, 844.0)
	} else {
		(1200.0, 800.0)
	};
	let viewport = Viewport { width, height, scale: 1.0 };
	session
		.open("global-start-folder", current.to_owned(), viewport, false, "")
		.expect("Tern boots");
	let settings = &mut session.app().session.settings;
	settings.new_tabs = TabDir::Home;
	settings.new_blocks = NewBlocks::Shell;
	settings.start_folder = path_text(current);
	if phone {
		run(&mut session, "phone");
		run(&mut session, "home-indicator 34");
	}
	run(&mut session, "ready");
	session
}

fn path_text(path: &Path) -> String {
	path.to_string_lossy().replace('\\', "/")
}

fn mkdir(parent: &Path, name: &str) -> PathBuf {
	let dir = parent.join(name);
	std::fs::create_dir(&dir).unwrap();
	dir
}

fn background_session(session: &mut Session<Tern>) -> (u64, u64) {
	run(session, "session rename Primary");
	let primary = session.app().session.space;
	run(session, "session new Website");
	let website = session.app().session.space;
	run(session, "session switch Primary");
	(primary, website)
}

#[track_caller]
fn focused_dir(session: &mut Session<Tern>) -> PathBuf {
	run(session, "ready");
	session
		.app()
		.session
		.focused()
		.expect("terminal pane")
		.dir
		.path
		.canonicalize()
		.expect("terminal folder")
}

#[track_caller]
fn expect_dir(session: &mut Session<Tern>, expected: &Path) {
	assert_eq!(focused_dir(session), expected.canonicalize().unwrap());
}

#[track_caller]
fn expect_node(session: &mut Session<Tern>, selector: &str) {
	run(session, &format!("expect-node {selector:?}"));
}

#[track_caller]
fn expect_draft(session: &mut Session<Tern>, selector: &str, value: &str) {
	expect_node(session, selector);
	let ui = &session.app().ui;
	let input = ui.query_all(selector).unwrap()[0];
	assert_eq!(ui.input_value(input), value);
}

fn open_palette_command(session: &mut Session<Tern>, command: Command) {
	let query = format!("> {}", command.label_in(session.app()));
	run(session, &format!("palette {query:?}"));
}

#[test]
fn palette_folder_completion_changes_toolbar_and_shortcut_launches() {
	let root = tempfile::tempdir().unwrap();
	let inherited = mkdir(root.path(), "global");
	let project = mkdir(root.path(), "project folder");
	let mut session = boot(&inherited, false);
	open_palette_command(&mut session, Command::SetSessionStartFolder);
	run(&mut session, "key Enter");
	expect_draft(&mut session, DESKTOP_FOLDER_INPUT, "");
	run(&mut session, &format!("type {:?}", path_text(&root.path().join("proj"))));
	expect_node(&mut session, ".tn-session-start-folder .pp-item");
	run(&mut session, "key Down");
	run(&mut session, "key Enter");
	let completed = format!("{}/", path_text(&project));
	expect_draft(&mut session, DESKTOP_FOLDER_INPUT, &completed);
	run(&mut session, "key Enter");
	expect_dir(&mut session, &inherited);
	run(&mut session, "click .tb-add");
	expect_dir(&mut session, &project);

	// Launch from the original pane so inheriting its cwd would fail.
	run(&mut session, "tab 1");
	let shortcut = if cfg!(target_os = "macos") {
		"Meta+t"
	} else {
		"Meta+Shift+t"
	};
	run(&mut session, &format!("key {shortcut}"));
	expect_dir(&mut session, &project);

	open_palette_command(&mut session, Command::SetSessionStartFolder);
	run(&mut session, "key Enter");
	expect_draft(&mut session, DESKTOP_FOLDER_INPUT, &completed);
	run(&mut session, "key Meta+a");
	run(&mut session, "key Backspace");
	run(&mut session, "key Enter");
	run(&mut session, "click .tb-add");
	expect_dir(&mut session, &inherited);
}

fn sidebar_action(session: &mut Session<Tern>, command: Command) {
	run(session, &format!("click {INACTIVE_SESSION_HEAD:?} right"));
	let label = command.label_in(session.app());
	run(session, "ready");
	let ui = &mut session.app().ui;
	let row = ui
		.query_all("[role=menu]:not(.closing) > [role=menuitem]")
		.unwrap()
		.into_iter()
		.find(|&row| ui.text_content(row).starts_with(label.as_ref()))
		.unwrap_or_else(|| panic!("missing {label} menu item"));
	let at = ui.rect(row).raw().center();
	run(session, &format!("click {} {}", at.x, at.y));
}

fn type_desktop_folder(session: &mut Session<Tern>, value: &str) {
	expect_node(session, &format!("{DESKTOP_FOLDER_INPUT}:focus"));
	run(session, "key Meta+a");
	run(session, &format!("type {value:?}"));
}

#[test]
fn sidebar_edit_and_launch_follow_the_row_not_its_name_or_the_active_session() {
	let root = tempfile::tempdir().unwrap();
	let project = root.path().join("project folder");
	let project_path = path_text(&project);
	let mut session = boot(root.path(), false);
	run(&mut session, "tabs vertical");
	let (primary, website) = background_session(&mut session);
	let primary_pane = session.app().session.focus_id();

	sidebar_action(&mut session, Command::SetSessionStartFolder);
	type_desktop_folder(&mut session, &project_path);
	// Rename the background session while its editor is open.
	let app = session.app();
	app.session.rename_space(website, "Storefront".into());
	app.render();
	run(&mut session, "key Enter");
	assert!(
		session
			.app()
			.ui
			.query_all(DESKTOP_FOLDER_INPUT)
			.unwrap()
			.is_empty()
	);
	assert_eq!(session.app().session.space, primary);
	assert_eq!(session.app().session.focus_id(), primary_pane);

	sidebar_action(&mut session, Command::SetSessionStartFolder);
	expect_draft(&mut session, DESKTOP_FOLDER_INPUT, &project_path);
	run(&mut session, "key Escape");

	run(&mut session, &format!("hover {INACTIVE_SESSION_HEAD:?}"));
	run(&mut session, &format!("click \"{INACTIVE_SESSION_HEAD} [part=action]\""));
	assert_eq!(session.app().session.space, website);
	let probe = if cfg!(windows) {
		"if ((Get-Location).Path -eq $HOME) { 'tern-home:' + 'ok' }"
	} else {
		"test \"$PWD\" = \"$HOME\" && echo tern-home:'ok'"
	};
	run(&mut session, &format!("run {probe:?} done"));
	run(&mut session, "expect tern-home:ok");
	std::fs::create_dir(&project).unwrap();
	run(&mut session, "session switch Primary");
	sidebar_action(&mut session, Command::NewTab);
	assert_eq!(session.app().session.space, website);
	expect_dir(&mut session, &project);
	run(&mut session, "session switch Primary");

	sidebar_action(&mut session, Command::SetSessionStartFolder);
	expect_draft(&mut session, DESKTOP_FOLDER_INPUT, &project_path);
	type_desktop_folder(&mut session, "   ");
	run(&mut session, "key Enter");
	sidebar_action(&mut session, Command::NewTab);
	expect_dir(&mut session, root.path());
	run(&mut session, "session switch Primary");

	sidebar_action(&mut session, Command::SetSessionStartFolder);
	expect_draft(&mut session, DESKTOP_FOLDER_INPUT, "");
	type_desktop_folder(&mut session, &project_path);
	let app = session.app();
	app.session.close_space(website);
	app.session.new_space(Some("Storefront".into()));
	app.session.switch_space(primary);
	app.render();
	let alerts_before = app.ui.query_all(STALE_EDIT_ALERT).unwrap();
	run(&mut session, "key Enter");
	assert!(
		session
			.app()
			.ui
			.query_all(STALE_EDIT_ALERT)
			.unwrap()
			.into_iter()
			.any(|node| !alerts_before.contains(&node)),
		"submitting a stale editor reports failure"
	);
	assert_eq!(session.app().session.space, primary);
	sidebar_action(&mut session, Command::SetSessionStartFolder);
	expect_draft(&mut session, DESKTOP_FOLDER_INPUT, "");
}

#[test]
fn switcher_f3_edits_only_the_selected_session_and_preserves_find_next() {
	let root = tempfile::tempdir().unwrap();
	let project = mkdir(root.path(), "project folder");
	let project_path = path_text(&project);
	let mut session = boot(root.path(), false);
	let (primary, website) = background_session(&mut session);
	let primary_pane = session.app().session.focus_id();

	run(&mut session, "sessions");
	run(&mut session, "type Website");
	let query = session.app().ui.focused();
	run(&mut session, "key F3");
	type_desktop_folder(&mut session, &project_path);
	run(&mut session, "key Enter");
	assert_eq!(session.app().session.space, primary);
	assert_eq!(session.app().session.focus_id(), primary_pane);
	assert_eq!(session.app().ui.focused(), query);

	run(&mut session, "wait 300"); // Let the editor dismiss before clicking through it.
	run(&mut session, &format!("click \"{SELECTED_ROW} .cmdk-start-folder\""));
	expect_draft(&mut session, DESKTOP_FOLDER_INPUT, &project_path);
	run(&mut session, "key Meta+a");
	run(&mut session, "key Backspace");
	run(&mut session, "key Escape");
	run(&mut session, "key Enter");
	assert_eq!(session.app().session.space, website);
	run(&mut session, "tab new");
	expect_dir(&mut session, &project);

	open_palette_command(&mut session, Command::NewTab);
	expect_node(&mut session, SELECTED_ROW);
	let query = session.app().ui.focused();
	run(&mut session, "key F3");
	assert_eq!(session.app().ui.focused(), query);
	assert!(
		session
			.app()
			.ui
			.query_all(DESKTOP_FOLDER_INPUT)
			.unwrap()
			.is_empty()
	);
	run(&mut session, "key Escape");

	// F3 is Find Next on PCs; Apple uses a different shortcut.
	if !cfg!(target_os = "macos") {
		run(&mut session, r#"run "echo f3needle f3needle f3needle" done"#);
		run(&mut session, "find f3needle");
		run(&mut session, "click .tn-pane.on");
		let (_, hits, current, _) = tern::view::find::state(session.app()).unwrap();
		assert!(hits >= 2);
		run(&mut session, "key F3");
		let (_, _, next, _) = tern::view::find::state(session.app()).unwrap();
		assert_ne!(next.unwrap(), current.unwrap());
	}
}

#[track_caller]
fn tap_phone(session: &mut Session<Tern>, selector: &str) {
	// Advance the virtual springs only until the real control can be touched.
	for _ in 0..=20 {
		let ui = &session.app().ui;
		let at = ui
			.query_all(selector)
			.unwrap()
			.into_iter()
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
	panic!("could not tap {selector}");
}

fn open_phone_folder(session: &mut Session<Tern>, drawer_row: &str) {
	tap_phone(session, PHONE_MENU);
	tap_phone(session, &format!("{drawer_row} .dw-smore"));
	tap_phone(session, PHONE_FOLDER_ACTION);
}

fn type_phone_folder(session: &mut Session<Tern>, from: &str, to: &str) {
	tap_phone(session, PHONE_FOLDER_INPUT);
	run(session, &format!("select-text 0 {}", from.len()));
	run(session, &format!("commit {to:?}"));
}

fn save_phone_folder(session: &mut Session<Tern>) {
	tap_phone(session, PHONE_FOLDER_DONE);
	// Confirm dismisses the editor without waiting for the host to reply.
	expect_node(
		session,
		".ps-sheet[aria-hidden='true']:has(#tn-ph-session-folder), #tn-ps-scrim[hidden]",
	);
}

fn phone_launch_inactive(session: &mut Session<Tern>, target: u64) -> PathBuf {
	tap_phone(session, PHONE_MENU);
	tap_phone(session, PHONE_INACTIVE_ADD);
	assert_eq!(session.app().session.space, target);
	focused_dir(session)
}

#[test]
fn phone_new_terminal_respects_explicit_folder_and_in_tab_choices() {
	let root = tempfile::tempdir().unwrap();
	let project = mkdir(root.path(), "project folder");
	let mut session = boot(root.path(), true);
	open_phone_folder(&mut session, ".dw-space.on");
	type_phone_folder(&mut session, "", &path_text(&project));
	save_phone_folder(&mut session);

	let original = session.app().session.focus_id();
	tap_phone(&mut session, PHONE_NEW);
	tap_phone(&mut session, ".pn-new .pn-dir");
	tap_phone(&mut session, ".pn-new .ps-row:has(.ps-val)");
	tap_phone(&mut session, PHONE_TERMINAL);
	expect_dir(&mut session, root.path());
	let explicit = session.app().session.focus_id();
	assert_ne!(explicit, original);
	let target = session.app().session.space;
	let tabs = session.app().session.space_tabs(target).len();

	tap_phone(&mut session, PHONE_NEW);
	tap_phone(&mut session, ".pn-new .pn-place");
	tap_phone(&mut session, PHONE_TERMINAL);
	expect_dir(&mut session, root.path());
	assert_ne!(session.app().session.focus_id(), explicit);
	assert_eq!(session.app().session.space_tabs(target).len(), tabs);

	tap_phone(&mut session, PHONE_NEW);
	tap_phone(&mut session, PHONE_TERMINAL);
	expect_dir(&mut session, &project);
}

#[test]
fn phone_remote_folder_completion_launch_clear_and_interruption() {
	use tern::session::hosts::{LOCAL, host_of};

	let root = tempfile::tempdir().unwrap();
	let project = mkdir(root.path(), "project source");
	let archive = mkdir(root.path(), "project archive");
	std::fs::write(project.join(".tern-cwd-marker"), "").unwrap();
	let project_path = path_text(&project);
	let archive_path = path_text(&archive);
	let mut session = boot(root.path(), true);
	run(&mut session, "remote loopback tester@folder-box");
	let host = session.app().session.current_host();
	assert_ne!(host, LOCAL);
	let (primary, target) = background_session(&mut session);
	let primary_pane = session.app().session.focus_id();
	let expect_primary = |session: &mut Session<Tern>| {
		let s = &session.app().session;
		assert_eq!((s.space, s.focus_id()), (primary, primary_pane));
	};
	let select_suggestion = |session: &mut Session<Tern>, from: &str, prefix: &str, path: &str| {
		type_phone_folder(session, from, &path_text(&root.path().join(prefix)));
		expect_node(session, PHONE_FOLDER_SUGGESTION);
		tap_phone(session, PHONE_FOLDER_SUGGESTION);
		expect_draft(session, PHONE_FOLDER_INPUT, path);
	};

	let inherited = phone_launch_inactive(&mut session, target);
	assert_ne!(inherited, project.canonicalize().unwrap());
	run(&mut session, "session switch Primary");
	open_phone_folder(&mut session, ".dw-space:not(.on)");
	expect_draft(&mut session, PHONE_FOLDER_INPUT, "");
	select_suggestion(&mut session, "", "project s", &project_path);
	save_phone_folder(&mut session);
	expect_primary(&mut session);
	assert_eq!(phone_launch_inactive(&mut session, target), project.canonicalize().unwrap());
	assert_eq!(host_of(session.app().session.focus_id().unwrap()), host);
	// Verify the program's cwd, not just the path reported by the client.
	let probe = if cfg!(windows) {
		"if (Test-Path -LiteralPath .tern-cwd-marker) { 'tern-cwd:' + 'ok' }"
	} else {
		"test -f .tern-cwd-marker && echo tern-cwd:'ok'"
	};
	run(&mut session, &format!("run {probe:?} done"));
	run(&mut session, "expect tern-cwd:ok");

	run(&mut session, "session switch Primary");
	open_phone_folder(&mut session, ".dw-space:not(.on)");
	expect_draft(&mut session, PHONE_FOLDER_INPUT, &project_path);
	select_suggestion(&mut session, &project_path, "project a", &archive_path);
	run(&mut session, "remote state folder-box failed The connection went away");
	tap_phone(&mut session, PHONE_FOLDER_DONE);
	expect_node(&mut session, "#tn-ph-session-folder [role=alert]");
	expect_draft(&mut session, PHONE_FOLDER_INPUT, &archive_path);
	expect_primary(&mut session);

	tap_phone(&mut session, "#ps-back");
	run(&mut session, "remote state folder-box connected");
	tap_phone(&mut session, PHONE_FOLDER_ACTION);
	expect_draft(&mut session, PHONE_FOLDER_INPUT, &project_path);
	type_phone_folder(&mut session, &project_path, "   ");
	save_phone_folder(&mut session);
	expect_primary(&mut session);
	assert_eq!(phone_launch_inactive(&mut session, target), inherited);
}

#[test]
fn phone_new_tab_ignores_a_session_deleted_after_clicking() {
	let root = tempfile::tempdir().unwrap();
	let mut session = boot(root.path(), true);
	let original = session.app().session.space;
	for drawer in [true, false] {
		run(&mut session, "session new Website");
		let target = session.app().session.space;
		let (opener, button) = if drawer {
			(PHONE_MENU, ".dw-space.on .dw-sadd")
		} else {
			(PHONE_NEW, PHONE_TERMINAL)
		};
		tap_phone(&mut session, opener);
		expect_node(&mut session, button);
		let app = session.app();
		let node = app.ui.query_all(button).unwrap()[0];
		// Queue the click, then remove its target before dispatch.
		assert!(app.ui.click(node));
		app.session.switch_space(original);
		app.session.close_space(target);
		let replacement = app.session.new_space(Some("Website".into()));
		run(&mut session, "wait 1");
		assert_eq!(session.app().session.space, replacement);
		assert_eq!(session.app().session.space_tabs(replacement).len(), 1);

		if !drawer {
			tap_phone(&mut session, opener);
		}
		tap_phone(&mut session, button);
		assert_eq!(session.app().session.space_tabs(replacement).len(), 2);
		let app = session.app();
		app.session.switch_space(original);
		app.session.close_space(replacement);
		app.render();
	}
}
