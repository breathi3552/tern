//! Session identity and host connection checks for Start folder editing.

use stencil_i18n::tr;
use stencil_ui::{EventKind, Key, NodeId};

use super::Tern;
use crate::{
	browse::Source,
	session::{
		Session,
		hosts::{HostId, HostState, host_of, on_this_machine},
	},
	view::{
		self,
		git::pathpick::{self, Picker},
		services::Capability,
	},
};

/// The exact Session and host connection an editor opened for.
pub(in crate::view) struct Target {
	id:          u64,
	key:         String,
	opened_host: HostId,
	connection:  Option<u64>,
}

pub(in crate::view) enum Error {
	Gone,
	Disconnected,
	Unsupported,
}

impl Target {
	/// Captures the real remote host, never substituting the local filesystem.
	pub(in crate::view) fn capture(app: &Tern, id: u64) -> Result<(Self, String, String), Error> {
		let space = app.session.space_of(id).ok_or(Error::Gone)?;
		let host = host_of(id);
		let connection = if on_this_machine(host) {
			None
		} else {
			let generation = Self::connection(&app.session, host)?;
			if !app.session.supports_space_start_folder(host) {
				return Err(Error::Unsupported);
			}
			Some(generation)
		};
		let target =
			Self { id, key: space.key.clone(), opened_host: app.session.current_host(), connection };
		Ok((target, space.name.clone(), space.start_folder.clone().unwrap_or_default()))
	}

	pub(in crate::view) fn source(&self, session: &Session) -> Source {
		session.source_on(host_of(self.id))
	}

	fn connection(session: &Session, host: HostId) -> Result<u64, Error> {
		session
			.host(host)
			.filter(|h| h.link.state == HostState::Connected && h.link.client().is_some())
			.map(|h| h.link.incarnation)
			.ok_or(Error::Disconnected)
	}

	/// Rechecks the captured Session and host before browsing or saving.
	fn check(&self, session: &Session) -> Result<(), Error> {
		let space = session.space_of(self.id).ok_or(Error::Gone)?;
		if space.key != self.key {
			return Err(Error::Gone);
		}
		if let Some(opened) = self.connection
			&& Self::connection(session, host_of(self.id))? != opened
		{
			return Err(Error::Disconnected);
		}
		Ok(())
	}

	/// Both surfaces own the same draft. Only dismissal and errors differ.
	pub(in crate::view) fn bind(
		self,
		app: &mut Tern,
		owner: NodeId,
		picker: Picker,
		sheet: Option<NodeId>,
	) {
		let input = picker.input;
		app.ui
			.set_state(owner, Editor { target: self, picker, sheet });
		app.subscribe_tracked(owner, &[Capability::Browse, Capability::Session], move |app| {
			view::defer_tracked(&mut app.ui, move |app| Editor::sync(app, owner));
		});
		// Let the picker handle Enter on a highlighted completion first.
		app.ui.on_event(owner, EventKind::KeyDown, move |doc, ev| {
			if ev.target == input
				&& ev.key == Some(Key::Enter)
				&& !(ev.mods.primary || ev.mods.secondary || ev.mods.alt || ev.is_prevented())
			{
				ev.prevent();
				ev.stop();
				view::defer(doc, move |app| Editor::save(app, owner));
			}
		});
	}
}

pub(in crate::view) struct Editor {
	target:            Target,
	pub(super) picker: Picker,
	/// Suggestion rows of a phone sheet, or None for a desktop popup.
	sheet:             Option<NodeId>,
}

impl Editor {
	fn close(app: &mut Tern, owner: NodeId, sheet: Option<NodeId>) {
		if sheet.is_some() {
			view::phone_sheet::close(app);
		} else {
			super::cancel_editor(app, owner);
		}
	}

	pub(in crate::view) fn sync(app: &mut Tern, owner: NodeId) {
		let Some(editor) = app.ui.state::<Self>(owner) else {
			return;
		};
		let picker = editor.picker;
		if editor.target.opened_host != app.session.current_host() {
			Self::close(app, owner, editor.sheet);
		} else if editor.target.check(&app.session).is_err() {
			pathpick::invalidate_remote(&mut app.ui, picker);
		} else {
			pathpick::poll_picker(&mut app.ui, picker);
		}
	}

	pub(in crate::view) fn save(app: &mut Tern, owner: NodeId) {
		let Some(editor) = app.ui.state::<Self>(owner) else {
			return;
		};
		let sheet = editor.sheet;
		if editor.target.opened_host == app.session.current_host() {
			let value = app.ui.input_value(editor.picker.input);
			let result = editor.target.check(&app.session).and_then(|()| {
				app.session
					.set_session_start_folder(editor.target.id, value)
					.then_some(())
					.ok_or(Error::Unsupported)
			});
			if let Err(error) = result {
				return match sheet {
					Some(rows) => view::phone_start_folder::save_error(&mut app.ui, rows, error),
					None => error.show(app),
				};
			}
		}
		Self::close(app, owner, sheet);
	}
}

impl Error {
	pub(in crate::view) fn message(self) -> std::borrow::Cow<'static, str> {
		match self {
			Self::Gone => tr!("stage.session_link.the_session_is_gone"),
			Self::Disconnected => tr!("cli.session_hosts.the_host_is_not_connected"),
			Self::Unsupported => tr!("core.menus.session_start_folder_unsupported"),
		}
	}

	pub(in crate::view) fn show(self, app: &mut Tern) {
		stencil_kit::toast_level(&mut app.ui, stencil_kit::ToastLevel::Error, &self.message(), "");
	}
}
