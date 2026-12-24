//! The Session start-folder draft on the phone. The sheet owns the input
//! and suggestions; the shared target alone validates and saves it.

use stencil_i18n::tr;
use stencil_ui::{Document, EventKind, Key, NodeId, ui};
use tern_icons::Icon;

use super::{
	Tern, defer,
	menus::session_folder::{Save, Target},
	phone_sheet::{self, Dismiss, Parts, Spec},
	services::{Capability, after_views},
};
use crate::browse::Source;

struct Editor {
	target:      Target,
	source:      Source,
	pending:     Option<Save>,
	input:       NodeId,
	suggestions: NodeId,
	done:        NodeId,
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
	ui.set_state(editor, Editor { target, source, pending: None, input, suggestions, done });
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

fn refresh_suggestions(app: &mut Tern, node: NodeId) {
	let Some(editor) = app.ui.state::<Editor>(node) else {
		return;
	};
	let suggestions = editor.suggestions;
	let paths = match &editor.source {
		Source::Local => super::prefs::suggest_folder(app.ui.input_value(editor.input)),
		Source::Remote(_) => return,
	};
	show_suggestions(&mut app.ui, suggestions, &paths);
}

fn show_suggestions(doc: &mut Document, suggestions: NodeId, paths: &[String]) {
	ui!(patch doc, suggestions =>
		<div hidden={paths.is_empty()}>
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
		</div>
	);
}

fn save(app: &mut Tern, node: NodeId) {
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
			app.ui.set_state(node, editor);
			error.show(app);
		},
	}
}

fn poll(app: &mut Tern) {
	let Some(node) = app.ui.get_element_by_id("tn-ph-session-folder") else {
		return;
	};
	if !app
		.ui
		.state::<Editor>(node)
		.is_some_and(|editor| editor.pending.is_some())
	{
		return;
	}
	let mut editor = app
		.ui
		.take_state::<Editor>(node)
		.expect("pending Session folder");
	let value = editor.pending.as_ref().expect("pending save").value();
	let same_draft = app.ui.input_value(editor.input) == value;
	match editor.target.poll(app, &mut editor.pending) {
		Ok(true) if same_draft => phone_sheet::close(app),
		result => {
			if editor.pending.is_none() {
				app.ui.remove_attr(editor.done, "disabled");
			}
			app.ui.set_state(node, editor);
			if let Err(error) = result {
				error.show(app);
			}
		},
	}
}
