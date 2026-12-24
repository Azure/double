//! Agent registration: the connection data and locations `config.sh` reads, the Default pool,
//! the agents in it, and the OAuth token the listener gets with the key it registered.

use azure_double_provider::form::fields;
use azure_double_provider::http::StatusCode;
use azure_double_provider::secret::opaque;
use azure_double_provider::{Call, Response};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::{Value, json};

use super::{
    Agent, Agents, CLOCK_SKEW_SECONDS, Grant, Holder, Organization, POOL_ID, TOKEN_LIFETIME,
    bad_request,
};
use crate::protocol::{
    decoded_query, error, json_response, oauth_error, organization_url, service_time,
};

const POOL_NAME: &str = "Default";
/// The service owner the agent's Azure Pipelines clients ask the location service for.
const SERVICE_OWNER: &str = "a85b8835-c1a1-4aac-ae97-1c3d0ba72dbd";

/// Each location the agent looks up by id in `OPTIONS _apis/`: id, area, resource name, route
/// template relative to the organization, and resource version.
const LOCATIONS: &[(&str, &str, &str, &str, u32)] = &[
    (
        "a8c47e17-4d56-4a56-92bb-de7ea7dc65be",
        "distributedtask",
        "pools",
        "_apis/distributedtask/pools/{poolId}",
        1,
    ),
    (
        "e298ef32-5878-4cab-993c-043836571f42",
        "distributedtask",
        "agents",
        "_apis/distributedtask/pools/{poolId}/agents/{agentId}",
        1,
    ),
    (
        "134e239e-2df3-4794-a6f6-24f1f19ec8dc",
        "distributedtask",
        "sessions",
        "_apis/distributedtask/pools/{poolId}/sessions/{sessionId}",
        1,
    ),
    (
        "c3a054f6-7a8a-49c0-944e-3a8e5d7adfd7",
        "distributedtask",
        "messages",
        "_apis/distributedtask/pools/{poolId}/messages/{messageId}",
        1,
    ),
    (
        "fc825784-c92a-4299-9221-998a02d1b54f",
        "distributedtask",
        "jobrequests",
        "_apis/distributedtask/pools/{poolId}/jobrequests/{requestId}",
        1,
    ),
    (
        "60aac929-f0cd-4bc8-9ce4-6b30e8f1b1bd",
        "distributedtask",
        "tasks",
        "_apis/distributedtask/tasks/{taskId}/{versionString}",
        1,
    ),
    (
        "8893bc5b-35b2-4be7-83cb-99e683551db4",
        "distributedtask",
        "records",
        "{scopeIdentifier}/_apis/distributedtask/hubs/{hubName}/plans/{planId}/timelines/{timelineId}/records",
        2,
    ),
    (
        "858983e4-19bd-4c5e-864c-507b59b58b12",
        "distributedtask",
        "feed",
        "{scopeIdentifier}/_apis/distributedtask/hubs/{hubName}/plans/{planId}/timelines/{timelineId}/records/{recordId}/feed",
        1,
    ),
    (
        "46f5667d-263a-4684-91b1-dff7fdcf64e2",
        "distributedtask",
        "logs",
        "{scopeIdentifier}/_apis/distributedtask/hubs/{hubName}/plans/{planId}/logs/{logId}",
        1,
    ),
    (
        "557624af-b29e-4c20-8ab0-0399d2204f3f",
        "distributedtask",
        "events",
        "{scopeIdentifier}/_apis/distributedtask/hubs/{hubName}/plans/{planId}/events",
        1,
    ),
];

impl Agents {
    pub(super) fn connection_data(&self, call: &Call<'_>, organization: &str) -> Response {
        let id = self.update(|db| db.organization(organization).id.clone());
        let url = organization_url(call);
        let user = json!({
            "id": "00000000-0000-0000-0000-000000000001",
            "descriptor": "Microsoft.TeamFoundation.ServiceIdentity;azure-double:agent",
            "subjectDescriptor": "s2s.azure-double-agent",
            "providerDisplayName": "Azure Double",
            "isActive": true,
            "properties": {},
        });
        json_response(
            StatusCode::OK,
            &json!({
                "authenticatedUser": user,
                "authorizedUser": user,
                "instanceId": id,
                "deploymentId": id,
                "deploymentType": "hosted",
                "webApplicationRelativeDirectory": format!("/{organization}/"),
                "locationServiceData": {
                    "serviceOwner": SERVICE_OWNER,
                    "defaultAccessMappingMoniker": "PublicAccessMapping",
                    "lastChangeId": 1,
                    "lastChangeId64": 1,
                    "accessMappings": [{
                        "displayName": "Public Access Mapping",
                        "moniker": "PublicAccessMapping",
                        "accessPoint": url.trim_end_matches('/'),
                        "serviceOwner": SERVICE_OWNER,
                        "virtualDirectory": "",
                    }],
                    "serviceDefinitions": [{
                        "serviceType": "LocationService2",
                        "identifier": "951917ac-a960-4999-8464-e3f0aa25b381",
                        "displayName": "Location Service",
                        "relativeToSetting": "fullyQualified",
                        "relativePath": "",
                        "serviceOwner": SERVICE_OWNER,
                        "toolId": "Framework",
                        "locationMappings": [{
                            "accessMappingMoniker": "PublicAccessMapping",
                            "location": url,
                        }],
                    }],
                },
            }),
        )
    }

    pub(super) fn list_agents(&self, call: &Call<'_>, organization: &str) -> Response {
        if call.param("poolId") != Some("1") {
            return pool_missing();
        }
        let name = match decoded_query(call, "agentName") {
            Ok(name) => name,
            Err(refusal) => return refusal,
        };
        let agents: Vec<Value> = self
            .read(organization, |org| {
                org.agents
                    .values()
                    .filter(|agent| {
                        name.as_deref()
                            .is_none_or(|name| agent.record["name"] == name)
                    })
                    .map(|agent| agent.record.clone())
                    .collect()
            })
            .unwrap_or_default();
        json_response(
            StatusCode::OK,
            &json!({ "count": agents.len(), "value": agents }),
        )
    }

    pub(super) fn add_agent(&self, call: &Call<'_>, organization: &str) -> Response {
        if call.param("poolId") != Some("1") {
            return pool_missing();
        }
        let Ok(input) = serde_json::from_slice::<Value>(call.request.body()) else {
            return bad_request("The request body must be a TaskAgent in JSON.");
        };
        let name = input["name"].as_str().unwrap_or_default().to_owned();
        let key = &input["authorization"]["publicKey"];
        let (Some(modulus), Some(exponent)) = (
            key["modulus"]
                .as_str()
                .and_then(|v| STANDARD.decode(v).ok()),
            key["exponent"]
                .as_str()
                .and_then(|v| STANDARD.decode(v).ok()),
        ) else {
            return bad_request(
                "The agent must send authorization.publicKey with its modulus and exponent.",
            );
        };
        if name.is_empty() {
            return bad_request("The agent must have a name.");
        }
        let token_url = format!("{}_apis/oauth2/token", organization_url(call));
        let created = self.update(|db| {
            if db.organizations.get(organization).is_some_and(|org| {
                org.agents
                    .values()
                    .any(|agent| agent.record["name"] == name.as_str())
            }) {
                return None;
            }
            let id = db.id();
            let client_id = db.guid();
            let mut record = input.clone();
            record["id"] = json!(id);
            record["status"] = json!("offline");
            record["enabled"] = json!(true);
            record["authorization"] = json!({
                "clientId": client_id,
                "authorizationUrl": token_url,
                "publicKey": key,
            });
            db.organization(organization).agents.insert(
                id,
                Agent {
                    record: record.clone(),
                    client_id: client_id.clone(),
                    modulus: modulus.clone(),
                    exponent: exponent.clone(),
                },
            );
            Some(record)
        });
        match created {
            Some(record) => json_response(StatusCode::OK, &record),
            None => error(
                StatusCode::CONFLICT,
                "TaskAgentExistsException",
                &format!("An agent named {name} already exists in the pool."),
            ),
        }
    }

    /// The OAuth 2.0 client credentials grant the listener sends with a JWT client assertion
    /// signed by the key it registered.
    pub(super) fn token(&self, call: &Call<'_>, organization: &str) -> Response {
        let form = fields(&String::from_utf8_lossy(call.request.body()));
        let field = |name: &str| form.get(name).map(String::as_str).unwrap_or_default();
        if field("grant_type") != "client_credentials"
            || field("client_assertion_type")
                != "urn:ietf:params:oauth:client-assertion-type:jwt-bearer"
        {
            return oauth_error("unsupported_grant_type");
        }
        let Ok((_, now)) = service_time(&self.clock) else {
            return oauth_error("invalid_request");
        };
        let audience = format!("{}_apis/oauth2/token", organization_url(call));
        let Some(agent) = self
            .read(organization, |org| {
                assertion_agent(org, field("client_assertion"), &audience, now)
            })
            .flatten()
        else {
            return oauth_error("invalid_client");
        };
        let Ok(token) = self.grant(organization, Holder::Listener(agent), now) else {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "RandomSourceUnavailable",
                "The operating system's random source returned no bytes for an access token.",
            );
        };
        json_response(
            StatusCode::OK,
            &json!({ "access_token": token, "token_type": "Bearer", "expires_in": TOKEN_LIFETIME }),
        )
    }

    /// Issues an access token for `organization` at `now`, and drops its expired ones.
    pub(super) fn grant(
        &self,
        organization: &str,
        holder: Holder,
        now: i64,
    ) -> Result<String, String> {
        let token = opaque()?;
        self.update(|db| {
            let tokens = &mut db.organization(organization).tokens;
            tokens.retain(|_, grant| now < grant.expires);
            tokens.insert(token.clone(), Grant::new(holder, now));
        });
        Ok(token)
    }
}

/// The agent whose registered key signed `assertion`, with `audience` and a lifetime that
/// includes `now`.
fn assertion_agent(org: &Organization, assertion: &str, audience: &str, now: i64) -> Option<u64> {
    let mut parts = assertion.split('.');
    let (Some(header), Some(payload), Some(signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let json_part = |part: &str| -> Option<Value> {
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).ok()?).ok()
    };
    let (Some(head), Some(claims)) = (json_part(header), json_part(payload)) else {
        return None;
    };
    let (Some(client), Some(not_before), Some(expires)) = (
        claims["iss"].as_str(),
        claims["nbf"].as_i64(),
        claims["exp"].as_i64(),
    ) else {
        return None;
    };
    if head["alg"] != "RS256"
        || claims["sub"] != client
        || claims["aud"] != audience
        || now + CLOCK_SKEW_SECONDS < not_before
        || now >= expires
    {
        return None;
    }
    let (&id, agent) = org
        .agents
        .iter()
        .find(|(_, agent)| agent.client_id == client)?;
    let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
    let key = ring::signature::RsaPublicKeyComponents {
        n: agent.modulus.as_slice(),
        e: agent.exponent.as_slice(),
    };
    key.verify(
        &ring::signature::RSA_PKCS1_2048_8192_SHA256,
        format!("{header}.{payload}").as_bytes(),
        &signature,
    )
    .ok()?;
    Some(id)
}

pub(super) fn locations() -> Response {
    let value: Vec<Value> = LOCATIONS
        .iter()
        .map(|(id, area, resource, template, version)| {
            json!({
                "id": id,
                "area": area,
                "resourceName": resource,
                "routeTemplate": template,
                "resourceVersion": version,
                "minVersion": "1.0",
                "maxVersion": "7.2",
                "releasedVersion": "7.1",
            })
        })
        .collect();
    json_response(
        StatusCode::OK,
        &json!({ "count": value.len(), "value": value }),
    )
}

pub(super) fn pools(call: &Call<'_>) -> Response {
    let name = match decoded_query(call, "poolName") {
        Ok(name) => name,
        Err(refusal) => return refusal,
    };
    let pool = json!({
        "id": POOL_ID,
        "name": POOL_NAME,
        "isHosted": false,
        "poolType": "automation",
        "size": 0,
    });
    let value: Vec<Value> = std::iter::once(pool)
        .filter(|_| {
            name.as_deref()
                .is_none_or(|name| name.eq_ignore_ascii_case(POOL_NAME))
        })
        .collect();
    json_response(
        StatusCode::OK,
        &json!({ "count": value.len(), "value": value }),
    )
}

fn pool_missing() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "TaskAgentPoolNotFoundException",
        "The organization has one agent pool, Default, with id 1.",
    )
}
