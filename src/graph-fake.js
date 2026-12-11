const fs = require("node:fs");
const path = require("node:path");

class GraphFake {
  constructor() {
    const tenantPath = path.resolve(__dirname, "..", "data", "tenant.json");
    this.tenant = JSON.parse(fs.readFileSync(tenantPath, "utf8"));
  }

  handle(method, pathname) {
    if (method !== "GET") {
      return this.error(405, "unsupportedOperation",
        `The fake does not support ${method} ${pathname}`);
    }

    if (pathname === "/v1.0/me") {
      const user = this.tenant.users.find((candidate) =>
        candidate.id === this.tenant.meUserId);
      return user ? this.ok(user) : this.error(404, "Request_ResourceNotFound",
        "The /me user is not present in the initial tenant.");
    }

    if (pathname === "/v1.0/users") {
      return this.collection("/users", this.tenant.users);
    }

    const userMatch = pathname.match(/^\/v1\.0\/users\/([^/]+)$/);
    if (userMatch) {
      const user = this.tenant.users.find((candidate) => candidate.id === userMatch[1]);
      return user ? this.ok(user) : this.resourceNotFound("user");
    }

    if (pathname === "/v1.0/groups") {
      const groups = this.tenant.groups.map(({ memberIds, ...group }) => group);
      return this.collection("/groups", groups);
    }

    const groupMatch = pathname.match(/^\/v1\.0\/groups\/([^/]+)$/);
    if (groupMatch) {
      const group = this.tenant.groups.find((candidate) => candidate.id === groupMatch[1]);
      if (!group) return this.resourceNotFound("group");
      const { memberIds, ...groupResponse } = group;
      return this.ok(groupResponse);
    }

    const membersMatch = pathname.match(/^\/v1\.0\/groups\/([^/]+)\/members$/);
    if (membersMatch) {
      const group = this.tenant.groups.find((candidate) => candidate.id === membersMatch[1]);
      if (!group) return this.resourceNotFound("group");
      const members = group.memberIds
        .map((id) => this.tenant.users.find((user) => user.id === id))
        .filter(Boolean);
      return this.collection(`/groups/${group.id}/members`, members);
    }

    const memberOfMatch = pathname.match(/^\/v1\.0\/users\/([^/]+)\/memberOf$/);
    if (memberOfMatch) {
      const user = this.tenant.users.find((candidate) => candidate.id === memberOfMatch[1]);
      if (!user) return this.resourceNotFound("user");
      const groups = this.tenant.groups
        .filter((group) => group.memberIds.includes(user.id))
        .map(({ memberIds, ...group }) => group);
      return this.collection(`/users/${user.id}/memberOf`, groups);
    }

    return this.error(404, "unsupportedOperation",
      `The Graph operation ${method} ${pathname} is not supported by this fake.`);
  }

  ok(body) {
    return { status: 200, body };
  }

  collection(resource, values) {
    return {
      status: 200,
      body: {
        "@odata.context": `https://graph.microsoft.com/v1.0/$metadata#${resource}`,
        value: values,
      },
    };
  }

  resourceNotFound(resource) {
    return this.error(404, "Request_ResourceNotFound",
      `The requested ${resource} was not found in the initial tenant.`);
  }

  error(status, code, message) {
    return {
      status,
      body: {
        error: {
          code,
          message,
          innerError: {
            requestId: "local-azure-double",
            date: new Date().toISOString(),
          },
        },
      },
    };
  }
}

module.exports = { GraphFake };
