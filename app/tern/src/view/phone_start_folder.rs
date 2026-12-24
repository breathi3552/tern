//! The Session start-folder draft on the phone. The sheet owns the input
//! and suggestions; the shared target alone validates and saves it.

use stencil_i18n::tr;
use stencil_ui::{Document, EventKind, Key, NodeId, ui};
use tern_icons::Icon;

use super::{
	Tern, defer,
	menus::session_folder::{Error, Save, Target},
	phone_sheet::{self, Dismiss, Parts, Spec},
	services::{Capability, after_views},
};
use crate::{
	browse::{Entry, Source},
	daemon::client::{Depth, Listing},
	session::hosts::HostId,
};

const FOLDERS: usize = 8;

struct Editor {
	target:      Target,
	source:      Source,
	opened_host: HostId,
	folders:     Option<RemoteFolders>,
	pending:     Option<Save>,
	input:       NodeId,
	suggestions: NodeId,
	done:        NodeId,
}

/// One remote directory, reusable as the name prefix changes.
struct RemoteFolders {
	dir:     String,
	hidden:  bool,
	listing: Option<Listing>,
	entries: Vec<Entry>,
}

impl RemoteFolders {
	fn matches(&self, dir: &str, leaf: &str) -> bool {
		self.dir == dir && self.hidden == leaf.starts_with('.')
	}

	fn suggestions(&self, leaf: &str) -> Vec<String> {
		let prefix = leaf.to_lowercase();
		self
			.entries
			.iter()
			.filter(|entry| entry.name().to_lowercase().starts_with(&prefix))
			.take(FOLDERS)
			.map(|entry| format!("{}{}", self.dir, entry.name()))
			.collect()
	}
}

#[derive(Clone)]
struct Pick(String);

/// The palette uses the same editor without an underlying action page.
pub(super) fn open(app: &mut Tern, id: u64) {
	let Some((target, name, value)) = capture(app, id) else {
		return;
	};
	phone_sheet::open(
		app,
		Spec::new(name)
			.dismiss(Dismiss::Cancel)
			.at(phone_sheet::Detent::Medium),
		move |app, parts| mount(app, parts, parts.page, None, target, &value),
	);
}

/// Back from the drawer's editor returns to the Session actions.
pub(super) fn push(app: &mut Tern, id: u64, parts: Parts, opener: NodeId) {
	let Some((target, name, value)) = capture(app, id) else {
		return;
	};
	phone_sheet::push(app, name, move |app, page| {
		mount(app, parts, page, Some(opener), target, &value);
	});
}

fn capture(app: &mut Tern, id: u64) -> Option<(Target, String, String)> {
	let target = match Target::capture(app, id) {
		Ok(target) => target,
		Err(error) => {
			error.show(app);
			return None;
		},
	};
	let space = app.session.space_of(id).expect("captured Session");
	Some((target, space.name.clone(), space.start_folder.clone().unwrap_or_default()))
}

fn mount(
	app: &mut Tern,
	parts: Parts,
	page: NodeId,
	opener: Option<NodeId>,
	target: Target,
	value: &str,
) {
	let ui = &mut app.ui;
	let mut input = NodeId::default();
	let mut suggestions = NodeId::default();
	let label = tr!("prefs.pages.start_folder");
	let editor = ui!(retain ui, page =>
		<section id="tn-ph-session-folder" class="ph-session-folder">
			<div class="ph-session-folder-field">
				<span id="tn-ph-session-folder-label" class="ph-session-folder-label">{label}</span>
				<input ref={&mut input} id="tn-ph-session-folder-input" type="text"
					aria-labelledby="tn-ph-session-folder-label"
					autocomplete="off" autocapitalize="off" spellcheck="false" enterkeyhint="done"/>
			</div>
			<div ref={&mut suggestions}/>
		</section>
	);
	let done = ui!(retain ui, parts.end =>
		<button id="tn-ph-session-folder-done" class="ps-done" type="button" data-preserve-focus=""
			on:click={move |doc, _| defer(doc, move |app| save(app, editor))}>
			{tr!("phone.sheet.done")}
		</button>
	);
	ui.set_attr(parts.done, "hidden", true);
	if opener.is_some() {
		ui.add_class(parts.root, "ph-session-folder-editing");
	}
	let source = target.source();
	let remote = matches!(&source, Source::Remote(_));
	ui.set_state(editor, Editor {
		target,
		source,
		opened_host: app.session.current_host(),
		folders: None,
		pending: None,
		input,
		suggestions,
		done,
	});
	ui.on_action::<Pick>(editor, move |doc, Pick(value)| {
		set_draft(doc, input, value);
		defer(doc, move |app| draft_changed(app, editor));
		true
	});
	ui.on_event(input, EventKind::Input, move |doc, _| {
		defer(doc, move |app| draft_changed(app, editor));
	});
	ui.on_event(input, EventKind::KeyDown, move |doc, ev| {
		if ev.key == Some(Key::Enter) && !(ev.mods.primary || ev.mods.secondary || ev.mods.alt) {
			ev.prevent();
			ev.stop();
			defer(doc, move |app| save(app, editor));
		}
	});
	set_draft(ui, input, value);
	phone_sheet::on_leave(app, move |app| {
		app.ui.take_state::<Editor>(editor);
		if let Some(opener) = opener
			&& phone_sheet::is_open(app)
		{
			app.ui.remove(done);
			app.ui.remove_attr(parts.done, "hidden");
			app.ui.remove_class(parts.root, "ph-session-folder-editing");
			app.ui.focus(opener);
		}
	});
	if remote {
		after_views(app, editor, &[Capability::Browse, Capability::Session], poll);
	}
	refresh_suggestions(app, editor);
}

fn set_draft(doc: &mut Document, input: NodeId, value: &str) {
	doc.set_input_value(input, value);
	doc.focus(input);
	let end = value.chars().count();
	doc.select_input_range(input, end, end);
}

fn draft_changed(app: &mut Tern, node: NodeId) {
	if let Some(editor) = app.ui.state_mut::<Editor>(node)
		&& matches!(editor.pending, Some(Save::Validating { .. }))
	{
		editor.pending = None;
		let done = editor.done;
		app.ui.remove_attr(done, "disabled");
	}
	refresh_suggestions(app, node);
}

/// Split the protocol spelling, not the client's filesystem path.
fn remote_prefix(value: &str) -> (&str, &str) {
	let value = value.trim();
	match value.rfind('/') {
		Some(at) => value.split_at(at + 1),
		None if value == "~" => ("~/", ""),
		None => ("~/", value),
	}
}

fn refresh_suggestions(app: &mut Tern, node: NodeId) {
	if !check_target(app, node) {
		return;
	}
	let Some(mut editor) = app.ui.take_state::<Editor>(node) else {
		return;
	};
	let value = app.ui.input_value(editor.input);
	let paths = match &editor.source {
		Source::Local => super::prefs::suggest_folder(value),
		Source::Remote(client) => {
			let (dir, leaf) = remote_prefix(value);
			if let Some(folders) = &editor.folders
				&& folders.matches(dir, leaf)
			{
				if folders.listing.is_some() {
					app.ui.set_state(node, editor);
					return;
				}
				folders.suggestions(leaf)
			} else {
				let hidden = leaf.starts_with('.');
				editor.folders = Some(RemoteFolders {
					dir: dir.to_owned(),
					hidden,
					listing: Some(client.list_dir(dir, Depth::Children { hidden }, true)),
					entries: Vec::new(),
				});
				Vec::new()
			}
		},
	};
	show_suggestions(&mut app.ui, editor.suggestions, &paths, None);
	app.ui.set_state(node, editor);
}

enum Notice {
	ListingFailed,
	SaveFailed(Error),
}

fn show_suggestions(
	doc: &mut Document,
	suggestions: NodeId,
	paths: &[String],
	notice: Option<Notice>,
) {
	let message = match notice {
		Some(Notice::ListingFailed) => {
			Some(("status", tr!("stage.picker.could_not_list_the_folder")))
		},
		Some(Notice::SaveFailed(error)) => Some(("alert", error.message())),
		None => None,
	};
	ui!(patch doc, suggestions =>
		<div>
			if let Some((role, text)) = message {
				<p class="ps-note" role={role}>{text}</p>
			}
			if !paths.is_empty() {
				<h3 class="ps-section" id="tn-ph-session-folder-suggestions">{tr!("phone.start_folder.suggestions")}</h3>
				<div class="ps-group" role="group" aria-labelledby="tn-ph-session-folder-suggestions">
					for path in paths, key = path.clone() {
						<button class="ps-row ph-session-folder-suggestion" type="button"
							data-preserve-focus=""
							on:click={Pick(path.clone())}>
							<i:folder aria-hidden="true"/><span class="ps-lbl">{path.as_str()}</span>
						</button>
					}
				</div>
			}
		</div>
	);
}

/// Host switches render even when no outstanding request can wake the sheet.
pub(super) fn sync_target(app: &mut Tern) {
	if let Some(node) = app.ui.get_element_by_id("tn-ph-session-folder") {
		check_target(app, node);
	}
}

fn check_target(app: &mut Tern, node: NodeId) -> bool {
	let Some(editor) = app.ui.state::<Editor>(node) else {
		return false;
	};
	let switched = editor.opened_host != app.session.current_host();
	let result = match editor.source {
		Source::Local => Ok(()),
		Source::Remote(_) => editor.target.check(app),
	};
	if switched {
		let saving = editor.pending.is_some();
		phone_sheet::close(app);
		if saving && let Err(error) = result {
			error.show(app);
		}
		return false;
	}
	let Err(error) = result else {
		return true;
	};
	let editor = app
		.ui
		.state_mut::<Editor>(node)
		.expect("open Session folder");
	let (suggestions, done) = (editor.suggestions, editor.done);
	let listed = editor.folders.take().is_some();
	let saving = editor.pending.take().is_some();
	if listed && !saving {
		show_suggestions(&mut app.ui, suggestions, &[], Some(Notice::ListingFailed));
	}
	if saving {
		app.ui.remove_attr(done, "disabled");
		save_error(&mut app.ui, suggestions, error);
	}
	false
}

// A toast here would cover the disconnected host's Retry action.
fn save_error(doc: &mut Document, suggestions: NodeId, error: Error) {
	show_suggestions(doc, suggestions, &[], Some(Notice::SaveFailed(error)));
}

fn save(app: &mut Tern, node: NodeId) {
	if app
		.ui
		.state::<Editor>(node)
		.is_some_and(|editor| editor.opened_host != app.session.current_host())
	{
		check_target(app, node);
		return;
	}
	let Some(mut editor) = app.ui.take_state::<Editor>(node) else {
		return;
	};
	if editor.pending.is_some() {
		app.ui.set_state(node, editor);
		return;
	}
	let draft = app.ui.input_value(editor.input).to_owned();
	match editor.target.save(app, &draft) {
		Ok(None) => phone_sheet::close(app),
		Ok(Some(pending)) => {
			app.ui.set_attr(editor.done, "disabled", true);
			editor.pending = Some(pending);
			app.ui.set_state(node, editor);
		},
		Err(error) => {
			let suggestions = editor.suggestions;
			app.ui.set_state(node, editor);
			save_error(&mut app.ui, suggestions, error);
		},
	}
}

fn poll(app: &mut Tern) {
	let Some(node) = app.ui.get_element_by_id("tn-ph-session-folder") else {
		return;
	};
	if !check_target(app, node) {
		return;
	}
	let Some(mut editor) = app.ui.take_state::<Editor>(node) else {
		return;
	};
	if let Some(pending) = &editor.pending {
		let same_draft = app.ui.input_value(editor.input) == pending.value();
		let result = if !same_draft && matches!(pending, Save::Validating { .. }) {
			editor.pending = None;
			Ok(false)
		} else {
			editor.target.poll(app, &mut editor.pending)
		};
		match result {
			Ok(true) if same_draft => {
				phone_sheet::close(app);
				return;
			},
			Err(error) => {
				editor.folders = None;
				save_error(&mut app.ui, editor.suggestions, error);
			},
			Ok(_) => {},
		}
		if editor.pending.is_none() {
			app.ui.remove_attr(editor.done, "disabled");
		}
	}
	poll_suggestions(&mut app.ui, &mut editor);
	app.ui.set_state(node, editor);
}

fn poll_suggestions(doc: &mut Document, editor: &mut Editor) {
	let Some(folders) = &mut editor.folders else {
		return;
	};
	let Some(listing) = &folders.listing else {
		return;
	};
	let (entries, done) = listing.drain();
	folders.entries.extend(entries);
	if !done {
		return;
	}
	let failed = listing.error().is_some();
	folders.listing = None;
	let (dir, leaf) = remote_prefix(doc.input_value(editor.input));
	if folders.matches(dir, leaf) {
		let paths = if failed {
			Vec::new()
		} else {
			folders.suggestions(leaf)
		};
		show_suggestions(doc, editor.suggestions, &paths, failed.then_some(Notice::ListingFailed));
	}
	if failed {
		editor.folders = None;
	}
}
