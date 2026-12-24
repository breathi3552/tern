use std::path::Path;

use stencil_harness::{Session, Viewport};
use stencil_ui::ScrollBlock;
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

#[test]
fn phone_global_start_folder_suggestions_survive_a_language_change() {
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
