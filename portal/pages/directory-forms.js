// The Directory page's collections: how each lists its resources and how its editor reads and
// changes a resource. Every editor starts from the resource's import form (`document`), the same
// JSON `azure-double tenant resource set --resource` takes, so what the form doesn't show, such as
// a user's password or an application's requiredResourceAccess, goes back unchanged.

import { h, uid, uuid } from "./api.js";
import { certificates } from "./certificates.js";

// A group's members, in the relative form the directory stores and returns, so an added member
// reads the same as the ones already there.
const BIND = "directoryObjects/";
const NO_ROLE = "00000000-0000-0000-0000-000000000000";

// Controls. Each returns the element to place and, where it differs, the control to read.
const text = (value = "") => h("input", { type: "text", autocomplete: "off", spellcheck: "false", value: value ?? "" });
const area = (values = []) => h("textarea", { rows: Math.max(3, values.length + 1), spellcheck: "false", value: values.join("\n") });
function choose(options, value) {
  const select = h("select", {}, options.map(([key, label]) => h("option", { value: key }, label)));
  select.value = value ?? "";
  return select;
}
function check(label, checked) {
  const box = h("input", { type: "checkbox", id: uid("check"), checked: Boolean(checked) });
  return { box, element: h("div", { className: "check" }, box, h("label", { for: box.id }, label)) };
}
const lines = (control) => control.value.split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
// Sets `key` to `value`, or removes it when the value is empty, so no empty property is sent.
function put(document, key, value) {
  if (value === "" || value === undefined || value === null) delete document[key];
  else document[key] = value;
}
const idOf = (url) => String(url).split("/").pop();

// The name and kind every directory object shows in a picker: Name · kind · id.
export function directoryObjects(lookup) {
  return [
    ...lookup.users.map((item) => ({ id: item.id, label: `${item.displayName || item.id} · user · ${item.id}` })),
    ...lookup.groups.map((item) => ({ id: item.id, label: `${item.displayName || item.id} · group · ${item.id}` })),
    ...lookup.servicePrincipals.map((item) => ({ id: item.id, label: `${item.displayName || item.id} · service principal · ${item.id}` })),
  ];
}
const nameOf = (lookup, id) => [...lookup.users, ...lookup.groups, ...lookup.servicePrincipals].find((item) => item.id === id)?.displayName ?? id ?? "";
const rolesOf = (principal) => principal?.document?.appRoles ?? [];

function groupKind(group) {
  if (group.groupTypes?.includes("Unified")) return "Microsoft 365";
  if (group.securityEnabled && group.mailEnabled) return "Security, mail-enabled";
  if (group.securityEnabled) return "Security";
  return group.mailEnabled ? "Distribution" : "Other";
}
// The Microsoft Entra admin center's New group offers the Security and Microsoft 365 group types:
// https://learn.microsoft.com/en-us/entra/fundamentals/how-to-manage-groups#create-a-basic-group-and-add-members
const KINDS = { Security: [true, false], "Security, mail-enabled": [true, true], Distribution: [false, true] };

function users() {
  return {
    name: "users", label: "Users", thing: "user", file: "user.json",
    columns: ["Display name", "User principal name", "User type", "Id"],
    row: (item) => [item.displayName, item.document.userPrincipalName ?? "", item.document.userType ?? "Member", item.id],
    // The user principal name is unique in a tenant, so it links to the user's address.
    linked: 1,
    create: () => ({ id: uuid(), userType: "Member", accountEnabled: true }),
    form(document, isNew) {
      const name = text(document.displayName);
      const upn = text(document.userPrincipalName);
      const nickname = text(document.mailNickname);
      const type = choose([["Member", "Member"], ["Guest", "Guest"]], document.userType ?? "Member");
      const home = text(document["@azureDouble.homeTenantId"]);
      const enabled = check("Account enabled", document.accountEnabled ?? true);
      const password = text("");
      const force = check("Require a new password at next sign-in", document.passwordProfile?.forceChangePasswordNextSignIn);
      return {
        fields: [["Display name", name], ["User principal name", upn, "Such as pat@contoso.example."], ["Mail nickname", nickname],
          ["User type", type], ["Home tenant ID", home, "Guests only: the tenant the guest signs in from."], enabled.element,
          ["Password", password, isNew ? "A test password. Azure Double keeps it in plain text, so never use a real one."
            : "Leave empty to keep the current password. Azure Double keeps passwords in plain text, so never use a real one."],
          force.element],
        read() {
          put(document, "displayName", name.value.trim());
          put(document, "userPrincipalName", upn.value.trim());
          put(document, "mailNickname", nickname.value.trim());
          document.userType = type.value;
          put(document, "@azureDouble.homeTenantId", home.value.trim());
          document.accountEnabled = enabled.box.checked;
          if (password.value) document.passwordProfile = { ...document.passwordProfile, password: password.value };
          if (document.passwordProfile) document.passwordProfile.forceChangePasswordNextSignIn = force.box.checked;
          return document;
        },
      };
    },
  };
}

function groups() {
  return {
    name: "groups", label: "Groups", thing: "group", file: "group.json",
    columns: ["Display name", "Kind", "Direct members", "Id"],
    row: (item) => [item.displayName, groupKind(item.document), String(item.document["members@odata.bind"]?.length ?? 0), item.id],
    create: () => ({ id: uuid(), securityEnabled: true, mailEnabled: false, groupTypes: [] }),
    form(document, isNew, lookup) {
      const name = text(document.displayName);
      const nickname = text(document.mailNickname);
      const description = text(document.description);
      const current = groupKind(document);
      const kind = choose(Object.keys(KINDS).concat(current in KINDS ? [] : [current]).map((key) => [key, key]), current);
      const binds = document["members@odata.bind"] ?? [];
      const members = binds.map(idOf);
      const others = directoryObjects(lookup).filter((entry) => entry.id !== document.id && !members.includes(entry.id));
      const known = new Map(directoryObjects(lookup).map((entry) => [entry.id, entry.label]));
      const boxes = [...members.map((id) => [id, known.get(id) ?? `${id} · directory object · ${id}`, true]),
        ...others.map((entry) => [entry.id, entry.label, false])].map(([id, label, checked]) => ({ id, ...check(label, checked) }));
      const fieldset = h("fieldset", { className: "members" }, h("legend", {}, "Direct members"),
        boxes.length ? boxes.map((box) => box.element) : h("p", {}, "No users, groups, or service principals to add."));
      return {
        fields: [["Display name", name], ["Mail nickname", nickname, "The part of the group's email address before the @."],
          ["Description", description], ["Kind", kind, "The Microsoft Entra admin center also offers the Microsoft 365 group type. This page doesn't make Microsoft 365 groups."],
          fieldset],
        read() {
          put(document, "displayName", name.value.trim());
          put(document, "mailNickname", nickname.value.trim());
          put(document, "description", description.value.trim());
          if (kind.value in KINDS) [document.securityEnabled, document.mailEnabled] = KINDS[kind.value];
          const chosen = new Set(boxes.filter((box) => box.box.checked).map((box) => box.id));
          const kept = binds.filter((url) => chosen.has(idOf(url)));
          const added = boxes.filter((box) => box.box.checked && !members.includes(box.id)).map((box) => `${BIND}${box.id}`);
          if (binds.length || added.length) document["members@odata.bind"] = [...kept, ...added];
          return document;
        },
      };
    },
  };
}

const AUDIENCES = [["AzureADMyOrg", "This tenant only"], ["AzureADMultipleOrgs", "Any Microsoft Entra tenant"],
  ["AzureADandPersonalMicrosoftAccount", "Any tenant and personal Microsoft accounts"], ["PersonalMicrosoftAccount", "Personal Microsoft accounts only"]];
const PLATFORMS = [["web", "Web redirect URIs"], ["spa", "Single-page application redirect URIs"], ["publicClient", "Mobile and desktop redirect URIs"]];

function applications() {
  return {
    name: "applications", label: "Applications", thing: "application", file: "application.json",
    columns: ["Display name", "Application (client) ID", "Redirect URIs", "Certificates", "Id"],
    row: ({ displayName, id, document }) => [displayName, document.appId ?? "",
      String(PLATFORMS.reduce((sum, [key]) => sum + (document[key]?.redirectUris?.length ?? 0), 0)),
      String(document.keyCredentials?.length ?? 0), id],
    create: () => ({ id: uuid(), appId: uuid(), signInAudience: "AzureADMyOrg" }),
    form(document) {
      const name = text(document.displayName);
      const appId = text(document.appId);
      const audience = choose(AUDIENCES.some(([key]) => key === document.signInAudience) || !document.signInAudience
        ? AUDIENCES : [...AUDIENCES, [document.signInAudience, document.signInAudience]], document.signInAudience ?? "AzureADMyOrg");
      const uris = PLATFORMS.map(([key, label]) => [key, label, area(document[key]?.redirectUris)]);
      const keys = certificates(document.keyCredentials ?? []);
      return {
        fields: [["Display name", name], ["Application (client) ID", appId, "The appId clients send as client_id."],
          ["Supported account types", audience],
          ...uris.map(([, label, control]) => [label, control, "One URI per line."]), keys.element],
        read() {
          put(document, "displayName", name.value.trim());
          put(document, "appId", appId.value.trim());
          document.signInAudience = audience.value;
          for (const [key, , control] of uris) {
            if (document[key] || lines(control).length) document[key] = { ...document[key], redirectUris: lines(control) };
          }
          const credentials = keys.read();
          if (document.keyCredentials || credentials.length) document.keyCredentials = credentials;
          return document;
        },
        saved: (item) => keys.reset(item.document.keyCredentials ?? []),
      };
    },
  };
}

function servicePrincipals() {
  return {
    name: "servicePrincipals", label: "Service principals", thing: "service principal", file: "service-principal.json",
    columns: ["Display name", "Application (client) ID", "App roles", "Id"],
    row: ({ displayName, id, document }) => [displayName, document.appId ?? "", String(rolesOf({ document }).length), id],
    create: () => ({ id: uuid(), accountEnabled: true }),
    form(document) {
      const name = text(document.displayName);
      const appId = text(document.appId);
      const enabled = check("Account enabled", document.accountEnabled ?? true);
      const required = check("Callers need an app role assignment", document.appRoleAssignmentRequired);
      const roles = rolesOf({ document });
      return {
        fields: [["Display name", name], ["Application (client) ID", appId, "The appId of the application this service principal represents."],
          enabled.element, required.element,
          h("div", {}, h("h3", {}, "App roles"), roles.length === 0 ? h("p", {}, "This service principal defines no app roles.")
            : h("ul", {}, roles.map((role) => h("li", {}, h("code", {}, role.value ?? role.id), ` · ${role.displayName ?? ""}`))))],
        read() {
          put(document, "displayName", name.value.trim());
          put(document, "appId", appId.value.trim());
          document.accountEnabled = enabled.box.checked;
          if ("appRoleAssignmentRequired" in document || required.box.checked) document.appRoleAssignmentRequired = required.box.checked;
          return document;
        },
      };
    },
  };
}

function assignmentRole(lookup, resourceId, appRoleId) {
  if (appRoleId === NO_ROLE) return "Default access";
  const role = rolesOf(lookup.servicePrincipals.find((principal) => principal.id === resourceId)).find((entry) => entry.id === appRoleId);
  return role?.value ?? role?.displayName ?? appRoleId ?? "";
}

function appRoleAssignments() {
  const names = (lookup, document) => ({
    principal: nameOf(lookup, document.principalId), resource: nameOf(lookup, document.resourceId),
    role: assignmentRole(lookup, document.resourceId, document.appRoleId),
  });
  return {
    name: "appRoleAssignments", label: "App role assignments", thing: "app role assignment", file: "app-role-assignment.json",
    columns: ["Principal", "Resource", "App role", "Id"],
    row: (item, lookup) => {
      const { principal, resource, role } = names(lookup, item.document);
      return [item.resource.principalDisplayName ?? principal, item.resource.resourceDisplayName ?? resource, role, item.id];
    },
    title: (item, lookup) => { const { principal, role } = names(lookup, item.document); return `${principal} · ${role}`; },
    create: () => ({ id: uuid() }),
    form(document, isNew, lookup) {
      const principal = choose([["", "Choose a user, group, or service principal"],
        ...directoryObjects(lookup).map((entry) => [entry.id, entry.label])], document.principalId);
      const role = h("select", {}, h("option", { value: "" }, "Choose an app role"),
        lookup.servicePrincipals.map((resource) => h("optgroup", { label: resource.displayName || resource.id },
          h("option", { value: `${resource.id} ${NO_ROLE}` }, "Default access"),
          rolesOf(resource).map((entry) => h("option", { value: `${resource.id} ${entry.id}` },
            `${entry.value ?? entry.id} · ${entry.displayName ?? ""}`)))));
      role.value = document.resourceId ? `${document.resourceId} ${document.appRoleId}` : "";
      return {
        fields: [["Principal", principal, "The user, group, or service principal that gets the role."],
          ["App role", role, "Grouped by the service principal that defines it."]],
        read() {
          if (!principal.value) throw new Error("Choose a principal, then save again.");
          if (!role.value) throw new Error("Choose an app role, then save again.");
          const [resourceId, appRoleId] = role.value.split(" ");
          Object.assign(document, { principalId: principal.value, resourceId, appRoleId });
          return document;
        },
      };
    },
  };
}

function oauth2PermissionGrants() {
  const title = (document, lookup) => `${nameOf(lookup, document.clientId)} to ${nameOf(lookup, document.resourceId)}`;
  return {
    name: "oauth2PermissionGrants", label: "Permission grants", thing: "permission grant", file: "permission-grant.json",
    columns: ["Client", "Resource", "Consent type", "Scopes", "Id"],
    row: (item, lookup) => [nameOf(lookup, item.document.clientId), nameOf(lookup, item.document.resourceId),
      item.document.consentType === "Principal" ? `One user: ${nameOf(lookup, item.document.principalId)}` : "All users",
      item.document.scope ?? "", item.id],
    title: (item, lookup) => title(item.document, lookup),
    create: () => ({ id: uuid(), consentType: "AllPrincipals", scope: "" }),
    form(document, isNew, lookup) {
      const principals = lookup.servicePrincipals.map((entry) => [entry.id, `${entry.displayName || entry.id} · ${entry.id}`]);
      const client = choose([["", "Choose the client"], ...principals], document.clientId);
      const resource = choose([["", "Choose the resource"], ...principals], document.resourceId);
      const consent = choose([["AllPrincipals", "All users (AllPrincipals)"], ["Principal", "One user (Principal)"]], document.consentType);
      const user = choose([["", "Choose the user"], ...lookup.users.map((entry) => [entry.id, `${entry.displayName || entry.id} · ${entry.id}`])],
        document.principalId);
      const scope = text(document.scope);
      // The user applies only to one user's consent, so it shows only then.
      const shown = () => user.closest(".field")?.toggleAttribute("hidden", consent.value !== "Principal");
      consent.addEventListener("change", shown);
      return {
        mounted: shown,
        fields: [["Client", client, "The service principal of the app that calls the API."],
          ["Resource", resource, "The service principal of the API, such as Microsoft Graph."],
          ["Consent type", consent], ["User", user, "The user who consented."],
          ["Scopes", scope, "Delegated permissions, separated by spaces, such as openid profile User.Read."]],
        read() {
          if (!client.value || !resource.value) throw new Error("Choose the client and the resource, then save again.");
          Object.assign(document, { clientId: client.value, resourceId: resource.value, consentType: consent.value });
          put(document, "principalId", consent.value === "Principal" ? user.value : "");
          document.scope = scope.value.trim().split(/\s+/).filter(Boolean).join(" ");
          return document;
        },
      };
    },
  };
}

function organization() {
  return {
    name: "organization", label: "Tenant settings", thing: "tenant settings", file: "organization.json", fixed: true,
    columns: ["Display name", "Verified domains", "Id"],
    row: ({ displayName, id, document }) => [displayName, (document.verifiedDomains ?? []).map((domain) => domain.name).join(", "), id],
    form(document) {
      const name = text(document.displayName);
      const existing = document.verifiedDomains ?? [];
      const domains = area(existing.map((domain) => domain.name));
      return {
        fields: [["Display name", name], ["Verified domains", domains, "One domain per line. New domains are added as managed domains."]],
        read() {
          put(document, "displayName", name.value.trim());
          document.verifiedDomains = lines(domains).map((domain) => existing.find((entry) => entry.name === domain)
            ?? { name: domain, isDefault: false, isInitial: false, type: "Managed", capabilities: "None" });
          return document;
        },
      };
    },
  };
}

// An ARM subscription in the tenant. Its subscription ID names it, as Subscriptions_Get does, and
// Azure Double fills its resource id (/subscriptions/{subscriptionId}) and its tenant.
const STATES = ["Enabled", "Warned", "PastDue", "Disabled", "Deleted"];
function subscriptions() {
  return {
    name: "subscriptions", label: "Subscriptions", thing: "subscription", file: "subscription.json",
    key: "subscriptionId", keyLabel: "Subscription ID",
    columns: ["Display name", "State", "Subscription ID"],
    row: (item) => [item.displayName, item.document.state ?? "Enabled", item.id],
    create: () => ({ subscriptionId: uuid(), state: "Enabled" }),
    form(document) {
      const name = text(document.displayName);
      const state = choose(STATES.map((value) => [value, value]), document.state ?? "Enabled");
      return {
        fields: [["Display name", name], ["State", state]],
        read() {
          put(document, "displayName", name.value.trim());
          document.state = state.value;
          return document;
        },
      };
    },
  };
}

// An Azure role assignment, as Resource Manager returns it. Its name, a GUID, names it, and Azure
// Double fills its resource id, its principal's type, and the subscription of its role's id.
const ROLE_DEFINITIONS = "/providers/Microsoft.Authorization/roleDefinitions/";
function roleAssignments() {
  const roleOf = (document) => document.properties?.roleDefinitionId?.split("/").pop() ?? "";
  return {
    name: "roleAssignments", label: "Role assignments", thing: "role assignment", file: "role-assignment.json",
    key: "name", keyLabel: "Name",
    columns: ["Principal", "Role definition", "Scope", "Name"],
    row: (item, lookup) => [nameOf(lookup, item.document.properties.principalId), roleOf(item.document), item.document.properties.scope, item.id],
    title: (item, lookup) => `${nameOf(lookup, item.document.properties.principalId)} · ${item.document.properties.scope}`,
    create: () => ({ name: uuid(), properties: {} }),
    form(document, isNew, lookup) {
      const given = document.properties ?? {};
      const principal = choose([["", "Choose a user, group, or service principal"],
        ...directoryObjects(lookup).map((entry) => [entry.id, entry.label])], given.principalId);
      const role = text(roleOf(document));
      const scope = text(given.scope);
      const description = text(given.description);
      return {
        fields: [["Principal", principal, "The user, group, or service principal that gets the role."],
          ["Role definition", role, "The GUID of an Azure built-in role, such as acdd72a7-3385-48ef-bd42-f606fba81ae7 for Reader."],
          ["Scope", scope, "What the role applies to: /, or the ID of a subscription, a resource group, or a resource."],
          ["Description", description]],
        read() {
          if (!principal.value) throw new Error("Choose a principal, then save again.");
          // The id and the principal's type follow from the other fields, so Azure Double fills them again.
          delete document.id;
          const { principalType, ...properties } = given;
          // A full id goes as typed, so Azure Double checks the subscription that it names.
          const typed = role.value.trim();
          document.properties = { ...properties, principalId: principal.value,
            roleDefinitionId: typed.includes("/") ? typed : `${ROLE_DEFINITIONS}${typed}`, scope: scope.value.trim() };
          put(document.properties, "description", description.value.trim());
          return document;
        },
      };
    },
  };
}

export const COLLECTIONS = [users(), groups(), applications(), servicePrincipals(), appRoleAssignments(), oauth2PermissionGrants(),
  subscriptions(), roleAssignments(), organization()];
