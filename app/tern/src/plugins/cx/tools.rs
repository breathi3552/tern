//! Host tools (`tern.tools`) backed by the same registry and workspace context
//! as Carly (`crate::view::carly::tools`), gated by Tern's capability approval
//! model (`tools` for read-only discovery, context and read tools;
//! `tools.write` for mutating tools).
//!
//! Pane and session ids cross as the SDK numbers them ([`lua_id`]), both
//! ways: what `cx` hands out names the same place here.

use std::fmt::Write as _;

use mlua::{Lua, UserDataMethods, Value};
use serde_json::{Map, Value as Json, json};
use tern_carly::{Answer, Call, Origin};
use tern_plugins::{
	api::json::{from_json, to_json_at},
	replica::cap::authorize,
	vm::{Awaitable, Vm},
};

use super::{Cx, app_id, borrow, cap::Grants, lua_id};
use crate::{
	plugins::ops::Caller,
	session::{Session, hosts},
	view::{
		Tern,
		carly::tools::{self, Access, Outcome},
	},
};

/// Whether the VM making the call may read (`tools`) and mutate
/// (`tools.write`) through `tern.tools`. A plugin's VM has what the user
/// approved for it even when Carly called its export (`caller` only says
/// who the call acts for); Carly's own VMs reach every tool.
fn permissions(lua: &Lua, app: &Tern, caller: &Caller) -> mlua::Result<(bool, bool)> {
	let Some(plugin) = Vm::plugin_of(lua) else {
		return if caller.is_carly() {
			Ok((true, true))
		} else {
			Err(mlua::Error::runtime("capability permission denied: tools"))
		};
	};
	let declared = lua
		.app_data_ref::<Grants>()
		.map_or_else(Vec::new, |g| g.0.clone());
	let approved = app
		.session
		.plugin_approvals(hosts::LOCAL, &plugin, "window");
	let names = authorize(&declared, approved);
	let can_read = names.iter().any(|name| name == "tools");
	if !can_read {
		return Err(mlua::Error::runtime("capability permission denied: tools"));
	}
	let can_write = names.iter().any(|name| name == "tools.write");
	Ok((can_read, can_write))
}

/// The block an SDK id `value` (a number, or one written out) names, as the
/// id the tools resolve; anything else (a title, `@focused`, Tern's own id
/// from a tool's text) stays as it is.
fn app_block(session: &Session, value: &mut Json) {
	let n = match value {
		Json::Number(n) => n.as_i64(),
		Json::String(spec) => spec.trim().parse::<i64>().ok(),
		_ => None,
	};
	if let Some(id) = n.map(app_id).filter(|&id| session.pane(id).is_some()) {
		*value = Json::String(id.to_string());
	}
}

/// Converts the place arguments declared by the shared tools. Session name
/// strings (including native ids written out) are already tool specs.
fn app_ids(session: &Session, name: &str, args: &mut Json) {
	if name == "tasks" {
		return;
	}
	if matches!(name, "session" | "open" | "arrange")
		&& let Some(value) = args.get_mut("session")
		&& let Some(id) = value.as_i64().filter(|&id| id >= 0)
	{
		*value = app_id(id).into();
	}
	if let Some(block) = args.get_mut("block") {
		app_block(session, block);
	}
	if let Some(groups) = args.get_mut("tabs").and_then(Json::as_array_mut) {
		for group in groups {
			if let Some(blocks) = group.get_mut("blocks").and_then(Json::as_array_mut) {
				for block in blocks {
					app_block(session, block);
				}
			}
		}
	}
}

/// `text` with the ids of another host's blocks as the SDK numbers them
/// ([`lua_id`]); this machine's are the same either way.
fn sdk_ids(session: &Session, text: String) -> String {
	if !session
		.panes
		.iter()
		.any(|pane| hosts::host_of(pane.id) != hosts::LOCAL)
	{
		return text;
	}
	let mut out = String::with_capacity(text.len());
	let mut rest = text.as_str();
	while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
		let end = rest[start..]
			.find(|c: char| !c.is_ascii_digit())
			.map_or(rest.len(), |len| start + len);
		out.push_str(&rest[..start]);
		let digits = &rest[start..end];
		match digits.parse::<u64>() {
			Ok(id) if hosts::host_of(id) != hosts::LOCAL && session.pane(id).is_some() => {
				let _ = write!(out, "{}", lua_id(id));
			},
			_ => out.push_str(digits),
		}
		rest = &rest[end..];
	}
	out.push_str(rest);
	out
}

/// The JSON response shapes with session ids. Other tools' text does not
/// carry structured session ids, even if it happens to contain JSON.
#[derive(Clone, Copy)]
enum SessionFields {
	Operation,
	Window,
	Sessions,
	Rows,
}

fn session_fields(call: &Call) -> Option<SessionFields> {
	match call.name.as_str() {
		"session" => Some(SessionFields::Operation),
		"inspect" => match call
			.args
			.get("object")
			.and_then(Json::as_str)
			.unwrap_or("window")
		{
			"window" => Some(SessionFields::Window),
			"sessions" => Some(SessionFields::Sessions),
			"tabs" | "panes" | "agents" => Some(SessionFields::Rows),
			_ => None,
		},
		_ => None,
	}
}

fn sdk_session_field(value: &mut Json, key: &str) {
	if let Some(field) = value.get_mut(key)
		&& let Some(id) = field.as_u64()
	{
		*field = lua_id(id).into();
	}
}

fn sdk_session_rows(page: &mut Json, key: &str) {
	if let Some(rows) = page.get_mut("rows").and_then(Json::as_array_mut) {
		for row in rows {
			sdk_session_field(row, key);
		}
	}
}

// Keep the existing inspect block-id conversion on JSON numbers, without
// interpreting paths, names or other string contents as IDs.
fn sdk_inspect_blocks(session: &Session, value: &mut Json) {
	match value {
		Json::Array(items) => items
			.iter_mut()
			.for_each(|item| sdk_inspect_blocks(session, item)),
		Json::Object(fields) => fields
			.values_mut()
			.for_each(|item| sdk_inspect_blocks(session, item)),
		Json::Number(n) => {
			if let Some(id) = n.as_u64()
				&& hosts::host_of(id) != hosts::LOCAL
				&& session.pane(id).is_some()
			{
				*n = lua_id(id).into();
			}
		},
		_ => {},
	}
}

fn sdk_session_ids(session: &Session, text: String, shape: SessionFields) -> String {
	let Ok(mut value) = serde_json::from_str::<Json>(&text) else {
		return text;
	};
	match shape {
		SessionFields::Operation | SessionFields::Window => {
			sdk_session_field(&mut value, "current_session");
			sdk_session_field(&mut value, "created");
			sdk_session_rows(&mut value, "id");
			if let Some(sessions) = value.get_mut("sessions") {
				sdk_session_rows(sessions, "id");
			}
			for key in ["tabs", "panes"] {
				if let Some(page) = value.get_mut(key) {
					sdk_session_rows(page, "session");
				}
			}
		},
		SessionFields::Sessions => sdk_session_rows(&mut value, "id"),
		SessionFields::Rows => sdk_session_rows(&mut value, "session"),
	}
	if !matches!(shape, SessionFields::Operation | SessionFields::Sessions)
		&& session
			.panes
			.iter()
			.any(|pane| hosts::host_of(pane.id) != hosts::LOCAL)
	{
		sdk_inspect_blocks(session, &mut value);
	}
	value.to_string()
}

fn answer_json(session: &Session, answer: Answer, shape: Option<SessionFields>) -> Json {
	let mut out = Map::with_capacity(3);
	let text = if let Some(shape) = shape.filter(|_| !answer.error) {
		sdk_session_ids(session, answer.text, shape)
	} else {
		sdk_ids(session, answer.text)
	};
	out.insert(String::from("text"), Json::String(text));
	out.insert(String::from("error"), Json::Bool(answer.error));
	if !answer.images.is_empty() {
		out.insert(
			String::from("images"),
			Json::Array(
				answer
					.images
					.into_iter()
					.map(|image| json!({ "mime": image.mime, "data": image.data }))
					.collect(),
			),
		);
	}
	Json::Object(out)
}

/// Registers the private `_tools_*` bridge methods called by `tern.tools`.
pub(super) fn methods<'a, M: UserDataMethods<Cx<'a>>>(methods: &mut M) {
	methods.add_method("_tools_list", |lua, cx, ()| {
		let app = borrow(&cx.app)?;
		let (_, can_write) = permissions(lua, &app, &cx.caller)?;
		let list = lua.create_table()?;
		for builtin in tools::plugin_builtins() {
			if !can_write && matches!(builtin.access, Access::Write) {
				continue;
			}
			let row = lua.create_table_with_capacity(0, 5)?;
			row.set("name", &*builtin.tool.name)?;
			row.set("label", &*builtin.tool.label)?;
			row.set("description", builtin.tool.description.as_str())?;
			row.set("parameters", from_json(lua, &builtin.tool.parameters)?)?;
			row.set("access", builtin.access.label())?;
			list.raw_push(row)?;
		}
		Ok(list)
	});

	methods.add_method("_tools_context", |lua, cx, target: Option<i64>| {
		let mut app = borrow(&cx.app)?;
		permissions(lua, &app, &cx.caller)?;
		let target = target.map(app_id).or_else(|| app.session.focus_id());
		let context = tools::context(&mut app, target);
		Ok(sdk_ids(&app.session, context))
	});

	methods.add_method("_tools_call", |lua, cx, (name, raw_args): (String, Option<Value>)| {
		let mut app = borrow(&cx.app)?;
		let (_, can_write) = permissions(lua, &app, &cx.caller)?;
		let mut args = match raw_args {
			None | Some(Value::Nil) => Json::Object(Map::new()),
			Some(value) => {
				let json = to_json_at(&value, "args")?;
				if !json.is_object() {
					return Err(mlua::Error::runtime("tern.tools.call: args must be a table"));
				}
				json
			},
		};
		let builtin = tools::find_plugin_tool(&name)
			.ok_or_else(|| mlua::Error::runtime(format!("tern.tools.call: unknown tool `{name}`")))?;
		if builtin.writes(&args) && !can_write {
			return Err(mlua::Error::runtime("capability permission denied: tools.write"));
		}
		app_ids(&app.session, &name, &mut args);
		let call = Call { id: String::new(), name, args, origin: Origin::User };
		let shape = session_fields(&call);
		match tools::run_builtin(&mut app, builtin, &call, &cx.caller) {
			Outcome::Now(answer) => {
				let data = Awaitable::hold(lua, "tool")?;
				let id = data.borrow::<Awaitable>()?.id;
				let value = from_json(lua, &answer_json(&app.session, answer, shape))?;
				Awaitable::settle(lua, id, Ok(value));
				Ok(data)
			},
			// Each wait answers at its own expiry (a terminal's `wait_ms`, the
			// process sampler's ten seconds); its deadline is only its next poll.
			Outcome::Wait(mut wait) => {
				crate::plugins::pending::hold(lua, &mut app, "tool", None, move |app, now| {
					wait
						.step(app, now)
						.map(|answer| Ok(answer_json(&app.session, answer, shape)))
				})
			},
		}
	});
}
