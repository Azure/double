// Where the portal opens a service, a resource type or a directory entry, shared by the All services
// page and the search box so both lead to the same place.

// The services that have a portal page of their own.
export const PAGES = { directory: "directory.html", faults: "faults.html", devops: "devops.html" };

// A resource type's view on the All services page: its resources across every subscription.
export const typeLink = (type) => `./all-services.html?type=${encodeURIComponent(type)}`;

// A service's own page, or its row on the All services page.
export const serviceLink = (name) => (Object.hasOwn(PAGES, name) ? `./${PAGES[name]}` : `./all-services.html#${serviceRow(name)}`);

// The ID of the cell that names a service on the All services page.
export const serviceRow = (name) => `service-${name}`;

// A tenant's object on the Directory page, such as a user or a subscription, opened in its editor.
export const directoryLink = (tenant, collection, id) => `./directory.html?${new URLSearchParams({ tenant, collection, id })}`;
