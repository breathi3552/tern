//! Session identity and host connection checks for Start folder editing.

use stencil_i18n::tr;

use super::Tern;
use crate::{
	browse::Source,
	daemon::client::Client,
	session::{
		Session,
		hosts::{HostId, HostState, host_of, on_this_machine},
	},
};

/// The exact Session and host connection an editor opened for.
pub(in crate::view) struct Target {
	id:          u64,
	key:         String,
	opened_host: HostId,
	remote:      Option<(Client, u64)>,
}

pub(in crate::view) enum Error {
	Gone,
	Disconnected,
	Unsupported,
}

impl Target {
	/// Captures the real remote host, never substituting the local filesystem.
	pub(in crate::view) fn capture(app: &Tern, id: u64) -> Result<Self, Error> {
		let space = app.session.space_of(id).ok_or(Error::Gone)?;
		let remote = if on_this_machine(host_of(id)) {
			None
		} else {
			let (client, connection) = Self::connected(&app.session, id)?;
			Some((client.clone(), connection))
		};
		Ok(Self { id, key: space.key.clone(), opened_host: app.session.current_host(), remote })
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

	fn connected(session: &Session, id: u64) -> Result<(&Client, u64), Error> {
		let host = session
			.host(host_of(id))
			.filter(|host| host.link.state == HostState::Connected)
			.ok_or(Error::Disconnected)?;
		let client = host.link.client().ok_or(Error::Disconnected)?;
		if !session.supports_space_start_folder(host.id) {
			return Err(Error::Unsupported);
		}
		Ok((client, host.link.incarnation))
	}

	/// Rechecks the captured Session and host before browsing or saving.
	pub(in crate::view) fn check(&self, session: &Session) -> Result<(), Error> {
		if !session
			.space_of(self.id)
			.is_some_and(|space| space.key == self.key)
		{
			return Err(Error::Gone);
		}
		if let Some((client, connection)) = &self.remote {
			let (current, incarnation) = Self::connected(session, self.id)?;
			if !client.same(current) || *connection != incarnation {
				return Err(Error::Disconnected);
			}
		}
		Ok(())
	}

	pub(in crate::view) fn submit(&self, session: &mut Session, value: &str) -> Result<(), Error> {
		self.check(session)?;
		session
			.set_session_start_folder(self.id, value)
			.then_some(())
			.ok_or(Error::Gone)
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
