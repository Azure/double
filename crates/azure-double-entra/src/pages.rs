use std::fmt::Write as _;

use azure_double_directory::Resource;
use azure_double_provider::{Call, Host, Response, http::StatusCode};
use serde_json::{Map, Value};

use super::{
    TenantRead,
    protocol::{encode, html},
    respond::html_response,
    text,
};

pub(super) fn enabled(user: &Map<String, Value>) -> bool {
    user.get("accountEnabled") == Some(&Value::Bool(true))
        && matches!(text(user, "userType"), "Member" | "Guest")
        && !text(user, "userPrincipalName").is_empty()
}

fn label(object: &Map<String, Value>, fallback: &str) -> String {
    let name = text(object, "displayName");
    html(if name.is_empty() {
        text(object, fallback)
    } else {
        name
    })
}

fn row(user: &Map<String, Value>, local_password: bool) -> String {
    let name = label(user, "userPrincipalName");
    let address = html(text(user, "userPrincipalName"));
    let login = if text(user, "userType") == "Guest" && !local_password {
        html(text(user, "mail"))
    } else {
        address.clone()
    };
    let initials: String = text(user, "displayName")
        .split_whitespace()
        .filter_map(|word| word.chars().next())
        .take(2)
        .collect();
    let initials = html(&initials);
    format!(
        r#"<button class="account" name="username" value="{address}" data-login="{login}" aria-label="Sign in as {name}, {address}">
        <span aria-hidden="true">{initials}</span><span><strong>{name}</strong><br>{address}</span></button>"#
    )
}

pub(super) fn picker<'a, T: TenantRead + 'a>(
    call: &Call<'_>,
    app: &Map<String, Value>,
    tenants: impl IntoIterator<Item = &'a T>,
    offer_guest: impl Fn(&Resource) -> bool,
) -> Response {
    let mut rows = String::new();
    let mut names = Vec::new();
    let mut links = String::new();
    let mut has_accounts = false;
    for tenant in tenants {
        let name = label(tenant.graph(), "id");
        if let Some(portal) = call.origins.get(Host::Portal) {
            let id = encode(text(tenant.graph(), "id"));
            let href = html(&format!(
                "{portal}directory.html?tenant={id}&collection=users"
            ));
            write!(links, r#"<a href="{href}">Users · {name}</a>"#).expect("write to string");
        }
        names.push(name);
        for user in tenant.users().into_iter().filter(|u| enabled(u.graph())) {
            has_accounts = true;
            if text(user.graph(), "userType") == "Member" || offer_guest(user) {
                rows.push_str(&row(user.graph(), tenant.password(user.id()).is_some()));
            }
        }
    }
    let app = label(app, "appId");
    let names = names.join(", ");
    let action = html(&call.request.uri().to_string());
    let mut choices = if !has_accounts {
        format!("<p>No enabled test accounts</p>{links}")
    } else if rows.is_empty() {
        format!("<p>No accounts available for one-click sign-in.</p>{links}")
    } else {
        format!(
            r#"<p id="helper">Select an account to sign in immediately.</p>
        <form id="accounts" method="post" action="{action}"><input type="hidden" name="path" value="pick">{rows}</form>"#
        )
    };
    if has_accounts {
        let script = include_str!("password.js");
        write!(
            choices,
            r#"<hr><details><summary>Use a password</summary>
        <p>Test password only. Never enter a real password.</p>
        <form method="post" action="{action}" autocomplete="off">
        <label for="username">Test user name</label><input id="username" name="username" title="Local test address" required>
        <label for="password">Test password</label><input id="password" name="password" title="Test password only" type="password" required>
        <button id="show" type="button" aria-controls="password" hidden>Show</button>
        <button id="submit" type="submit">Sign in</button>
        <button id="back" type="button" hidden>Back</button></form></details>
        <script>{script}</script>"#
        )
        .expect("write to string");
    }
    choices.push_str("<p>Test accounts only. Never enter a real password.</p>");
    card(&app, &names, "Pick an account", &choices)
}

pub(super) fn redirect_error(
    app: &Map<String, Value>,
    tenant: &Map<String, Value>,
    message: &str,
) -> Response {
    let mut page = card(
        &label(app, "appId"),
        &label(tenant, "id"),
        "Can't continue",
        &format!(
            r#"<p role="alert">{}</p>
    <p>Check the redirect URI in the local app registration. Start sign-in again from the app with a matching address.</p>"#,
            html(message)
        ),
    );
    *page.status_mut() = StatusCode::BAD_REQUEST;
    page
}

fn card(app: &str, names: &str, heading: &str, content: &str) -> Response {
    let style = include_str!("pages.css");
    html_response(format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>Local test sign-in</title><style>{style}</style>
    <header>Azure Double - experimental and not for production use</header>
    <main><b>LOCAL EMULATOR</b><p>{app} · {names}</p>
    <h1 tabindex="-1" autofocus>{heading}</h1>{content}</main></html>"#
    ))
}
