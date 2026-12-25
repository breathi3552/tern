//! Session identity, host connection checks, and acknowledged Start folder saves.

use stencil_i18n::tr;
use stencil_ui::NodeId;

use super::Tern;
use crate::{
	browse::Source,
	daemon::client::Client,
	session::hosts::{HostId, HostState, host_of, on_this_machine},
};

/// The exact Session and host connection an editor opened for.
pub(in crate::view) struct Target {
	id:          u64,
	key:         String,
	opened_host: HostId,
	remote:      Option<(Client, u64)>,
	pending:     Option<Save>,
}

/// A confirmed draft waiting on the remote host; local saves finish inline.
struct Save {
	value: String,
	reply: flume::Receiver<bool>,
}

pub(in crate::view) enum Error {
	Gone,
	Disconnected,
	Unsupported,
	NotSaved,
}

impl Target {
	/// Captures the real remote host, never substituting the local filesystem.
	pub(in crate::view) fn capture(app: &Tern, id: u64) -> Result<Self, Error> {
		let space = app.session.space_of(id).ok_or(Error::Gone)?;
		let remote = if on_this_machine(host_of(id)) {
			None
		} else {
			let (client, connection) = Self::connected(app, id)?;
			Some((client.clone(), connection))
		};
		Ok(Self {
			id,
			key: space.key.clone(),
			opened_host: app.session.current_host(),
			remote,
			pending: None,
		})
	}

	pub(in crate::view) fn host_switched(&self, app: &Tern) -> bool {
		self.opened_host != app.session.current_host()
	}

	pub(in crate::view) fn client(&self) -> Option<&Client> {
		self.remote.as_ref().map(|(client, _)| client)
	}

	pub(in crate::view) fn source(&self) -> Source {
		self.client().cloned().map_or(Source::Local, Source::Remote)
	}

	fn connected(app: &Tern, id: u64) -> Result<(&Client, u64), Error> {
		let host = app
			.session
			.host(host_of(id))
			.filter(|host| host.link.state == HostState::Connected)
			.ok_or(Error::Disconnected)?;
		let client = host.link.client().ok_or(Error::Disconnected)?;
		if !app.session.supports_space_start_folder(host.id) || !client.swaps_layouts() {
			return Err(Error::Unsupported);
		}
		Ok((client, host.link.incarnation))
	}

	/// Rechecks the captured Session and host before using a directory result.
	pub(in crate::view) fn check(&self, app: &Tern) -> Result<(), Error> {
		if !app
			.session
			.space_of(self.id)
			.is_some_and(|space| space.key == self.key)
		{
			return Err(Error::Gone);
		}
		if let Some((client, connection)) = &self.remote {
			let (current, incarnation) = Self::connected(app, self.id)?;
			if !client.same(current) || *connection != incarnation {
				return Err(Error::Disconnected);
			}
		}
		Ok(())
	}

	pub(in crate::view) fn saving(&self) -> bool {
		self.pending.is_some()
	}

	pub(in crate::view) fn abandon_save(&mut self) -> bool {
		self.pending.take().is_some()
	}

	/// `true` means the draft was saved inline. Remote saves finish on a wake.
	pub(in crate::view) fn submit(&mut self, app: &mut Tern, input: NodeId) -> Result<bool, Error> {
		if self.saving() {
			return Ok(false);
		}
		self.check(app)?;
		let value = app.ui.input_value(input).to_owned();
		let Some((client, connection)) = &self.remote else {
			return app
				.session
				.set_session_start_folder(self.id, &value)
				.then_some(true)
				.ok_or(Error::Gone);
		};
		let reply = app
			.session
			.publish_session_start_folder(self.id, &self.key, client, *connection, value.clone())
			.ok_or(Error::NotSaved)?;
		self.pending = Some(Save { value, reply });
		Ok(false)
	}
	/// Progress a pending remote save on session/directory wakes.
	/// `true` means the host confirmed the draft still shown in the editor.
	pub(in crate::view) fn poll(&mut self, app: &mut Tern, input: NodeId) -> Result<bool, Error> {
		let Some(save) = self.pending.take() else {
			return Ok(false);
		};
		let same_draft = app.ui.input_value(input) == save.value;
		self.check(app)?;
		match save.reply.try_recv() {
			Ok(true) => Ok(same_draft),
			Ok(false) => Err(Error::NotSaved),
			Err(flume::TryRecvError::Disconnected) => Err(Error::Disconnected),
			Err(flume::TryRecvError::Empty) => {
				self.pending = Some(save);
				Ok(false)
			},
		}
	}
}

impl Error {
	pub(in crate::view) fn message(self) -> std::borrow::Cow<'static, str> {
		match self {
			Self::Gone => tr!("stage.session_link.the_session_is_gone"),
			Self::Disconnected => tr!("cli.session_hosts.the_host_is_not_connected"),
			Self::Unsupported => tr!("core.menus.session_start_folder_unsupported"),
			Self::NotSaved => tr!("core.menus.session_start_folder_not_saved"),
		}
	}

	pub(in crate::view) fn show(self, app: &mut Tern) {
		stencil_kit::toast_level(&mut app.ui, stencil_kit::ToastLevel::Error, &self.message(), "");
	}
}
