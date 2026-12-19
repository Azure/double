// The portal's extension registry: which installed providers contribute a header action, pages,
// blades, and search providers, and how a search over those providers ranks what they return.
//
// This file has no DOM and no network access, so the same rules run in the portal and in tests.
// A provider is installed when the descriptor lists it. A provider the descriptor does not list
// has no entry here, so nothing loads its modules and nothing of it appears.

const PROVIDER_NAME = /^[a-z][a-z0-9-]*$/;
const PART_ID = /^[a-z][a-z0-9-]*$/;
const MODULE_SEGMENT = /^[A-Za-z0-9][A-Za-z0-9._-]*$/;

const isObject = (value) => value !== null && typeof value === "object" && !Array.isArray(value);
const text = (value) => (typeof value === "string" ? value.trim() : "");

/** True when `module` is a path inside the provider's own folder: `./extensions/<provider>/...`. */
export function isOwnModule(provider, module) {
  const prefix = `./extensions/${provider}/`;
  if (typeof module !== "string" || !module.startsWith(prefix)) return false;
  const segments = module.slice(prefix.length).split("/");
  return segments.every((segment) => segment !== ".." && segment !== "." && MODULE_SEGMENT.test(segment));
}

/**
 * True when `module` is a script the host can import: a path that ends in `.js` or `.mjs`. A
 * stylesheet, a data file, or a source map can be a supporting asset of a provider, never a module.
 */
export function isScript(module) {
  return typeof module === "string" && (module.endsWith(".js") || module.endsWith(".mjs"));
}

function appliesTo(value) {
  if (value === undefined || value === "all") return "all";
  if (Array.isArray(value) && value.length > 0 && value.every((type) => text(type))) {
    return value.map((type) => text(type).toLowerCase());
  }
  return null;
}

/**
 * The providers the server refused, as `{ provider, problem }` text. An entry whose provider or
 * problem is not text is left out, so the portal only ever shows words.
 */
function refusedBy(descriptor) {
  const list = isObject(descriptor) && Array.isArray(descriptor.refused) ? descriptor.refused : [];
  return list
    .filter((entry) => isObject(entry) && typeof entry.provider === "string" && typeof entry.problem === "string")
    .map((entry) => ({ provider: entry.provider, problem: entry.problem }));
}

/**
 * Builds a registry from the descriptor the portal's server returns. A declaration that breaks a
 * rule is left out and recorded in `problems`; the rest of the descriptor still applies. The
 * providers the server itself refused are in `refused`, for the portal to explain.
 */
export function createRegistry(descriptor) {
  const problems = [];
  const providers = [];
  const headerActions = [];
  const blades = [];
  const pages = [];
  const searchProviders = [];
  const list = isObject(descriptor) && Array.isArray(descriptor.extensions) ? descriptor.extensions : [];
  const seen = new Set();

  for (const entry of list) {
    const provider = isObject(entry) ? entry.provider : undefined;
    if (typeof provider !== "string" || !PROVIDER_NAME.test(provider)) {
      problems.push(`An extension has no valid provider name: ${JSON.stringify(provider)}.`);
      continue;
    }
    if (seen.has(provider)) {
      problems.push(`The provider ${provider} is listed twice; the first listing applies.`);
      continue;
    }
    seen.add(provider);
    providers.push({ provider, title: text(entry.title) || provider, summary: text(entry.summary) });
    const ids = new Set();
    const accept = (kind, part, id) => {
      const where = `${provider} ${kind} ${JSON.stringify(id)}`;
      if (typeof id !== "string" || !PART_ID.test(id)) {
        problems.push(`The ${where} needs an id of lowercase letters, digits, and hyphens.`);
        return false;
      }
      if (!isOwnModule(provider, part.module)) {
        problems.push(`The ${where} names a module outside its provider's folder: ${JSON.stringify(part.module)}.`);
        return false;
      }
      if (!isScript(part.module)) {
        problems.push(`The ${where} names a module that is not a script ending in .js or .mjs: ${JSON.stringify(part.module)}.`);
        return false;
      }
      if (ids.has(`${kind}/${id}`)) {
        problems.push(`The ${where} is declared twice; the first declaration applies.`);
        return false;
      }
      ids.add(`${kind}/${id}`);
      return true;
    };

    const actions = [entry.headerAction, ...(Array.isArray(entry.headerActions) ? entry.headerActions : [])]
      .filter((part) => part !== undefined);
    actions.forEach((part, index) => {
      if (!isObject(part)) return;
      if (index > 0 || headerActions.some((action) => action.provider === provider)) {
        problems.push(`The provider ${provider} declares more than one header action; only the first applies.`);
        return;
      }
      if (!text(part.label)) {
        problems.push(`The ${provider} header action ${JSON.stringify(part.id)} needs a label.`);
        return;
      }
      if (accept("header action", part, part.id)) {
        headerActions.push({ provider, id: part.id, label: text(part.label), module: part.module });
      }
    });

    for (const part of Array.isArray(entry.blades) ? entry.blades : []) {
      if (!isObject(part)) continue;
      const applies = appliesTo(part.appliesTo);
      if (applies === null) {
        problems.push(`The ${provider} blade ${JSON.stringify(part.id)} needs appliesTo "all" or a list of resource types.`);
        continue;
      }
      if (!text(part.title)) {
        problems.push(`The ${provider} blade ${JSON.stringify(part.id)} needs a title.`);
        continue;
      }
      if (accept("blade", part, part.id)) {
        blades.push({ provider, id: part.id, title: text(part.title), summary: text(part.summary), appliesTo: applies, module: part.module });
      }
    }

    for (const part of Array.isArray(entry.pages) ? entry.pages : []) {
      if (!isObject(part)) continue;
      if (!text(part.title)) {
        problems.push(`The ${provider} page ${JSON.stringify(part.id)} needs a title.`);
        continue;
      }
      if (!text(part.summary)) {
        problems.push(`The ${provider} page ${JSON.stringify(part.id)} needs a summary.`);
        continue;
      }
      if (accept("page", part, part.id)) {
        pages.push({ provider, id: part.id, title: text(part.title), summary: text(part.summary), module: part.module });
      }
    }

    for (const part of Array.isArray(entry.search) ? entry.search : []) {
      if (!isObject(part)) continue;
      if (!text(part.scope)) {
        problems.push(`The ${provider} search provider ${JSON.stringify(part.id)} needs a scope.`);
        continue;
      }
      if (accept("search provider", part, part.id)) {
        searchProviders.push({
          provider, id: part.id, scope: text(part.scope), label: text(part.label) || text(part.scope), module: part.module,
        });
      }
    }
  }

  return {
    problems,
    refused: refusedBy(descriptor),
    providers,
    headerActions,
    blades,
    pages,
    searchProviders,
    /** The blades that apply to a resource of `type`: shared blades first, then blades for that type. */
    bladesFor(type) {
      const wanted = typeof type === "string" ? type.toLowerCase() : "";
      const shared = blades.filter((blade) => blade.appliesTo === "all");
      const specific = blades.filter((blade) => blade.appliesTo !== "all" && blade.appliesTo.includes(wanted));
      return [...shared, ...specific];
    },
  };
}

const normalize = (value) => String(value ?? "").normalize("NFC").toLocaleLowerCase().trim();
const escape = (value) => value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

// How well one field matches the query: 0 exact, 1 starts with it, 2 a word starts with it, 3
// contains it; null when it does not.
function fieldRank(query, field) {
  const value = normalize(field);
  if (!value) return null;
  if (value === query) return 0;
  if (value.startsWith(query)) return 1;
  if (new RegExp(`(?:^|[^\\p{L}\\p{N}])${escape(query)}`, "u").test(value)) return 2;
  return value.includes(query) ? 3 : null;
}

/**
 * Ranks an item against a query: lower is better, null is no match. A match in the title always
 * beats a match in the subtitle, and a match in the subtitle beats one in a keyword. An item
 * whose provider matched it by other means (`matched: true`) ranks last.
 */
export function rankMatch(rawQuery, item) {
  const query = normalize(rawQuery);
  if (!query) return null;
  const inTitle = fieldRank(query, item.title);
  if (inTitle !== null) return inTitle;
  const inSubtitle = fieldRank(query, item.subtitle);
  if (inSubtitle !== null) return 10 + inSubtitle;
  const keywordFields = Array.isArray(item.keywords) ? item.keywords : [];
  const keywords = keywordFields.map((keyword) => fieldRank(query, keyword)).filter((rank) => rank !== null);
  if (keywords.length > 0) return 20 + Math.min(...keywords);
  return item.matched === true ? 30 : null;
}

function withTimeout(work, ms, label, controller) {
  let timer;
  const timeout = new Promise((_, reject) => {
    timer = setTimeout(() => {
      controller.abort();
      reject(new Error(`${label} did not answer within ${ms} ms.`));
    }, ms);
  });
  return Promise.race([work, timeout]).finally(() => clearTimeout(timer));
}

/**
 * Asks every installed search provider for results, ranks them, and groups them by scope.
 *
 * `load(searchProvider)` resolves to the provider's module, which exports
 * `search(query, { signal, limit })` and returns items `{ id, title, subtitle?, keywords?, href,
 * scope?, matched? }`. A provider that fails or is too slow is reported in `errors`; the others
 * still return. Groups come best match first, and each group holds at most `limit` results.
 */
export async function runSearch(registry, rawQuery, { load, limit = 8, timeoutMs = 4000 } = {}) {
  const query = String(rawQuery ?? "").trim();
  if (!query || registry.searchProviders.length === 0) return { query, groups: [], errors: [] };
  const errors = [];
  const answers = await Promise.all(registry.searchProviders.map(async (provider, order) => {
    const controller = new AbortController();
    try {
      const run = async () => {
        const module = await load(provider);
        return module.search(query, { signal: controller.signal, limit: limit * 4 });
      };
      const items = await withTimeout(run(), timeoutMs, `The search provider ${provider.provider}/${provider.id}`, controller);
      return (Array.isArray(items) ? items : []).map((item, index) => ({ item, provider, order, index }));
    } catch (error) {
      errors.push({ provider: provider.provider, id: provider.id, message: error instanceof Error ? error.message : String(error) });
      return [];
    }
  }));

  const ranked = [];
  for (const { item, provider, order, index } of answers.flat()) {
    if (!isObject(item) || !text(item.title)) continue;
    const rank = rankMatch(query, item);
    if (rank === null) continue;
    ranked.push({
      provider: provider.provider,
      providerId: provider.id,
      scope: text(item.scope) || provider.scope,
      id: String(item.id ?? `${provider.id}-${index}`),
      title: item.title,
      subtitle: item.subtitle ?? "",
      href: item.href ?? "",
      rank,
      order,
      index,
    });
  }
  ranked.sort((a, b) => a.rank - b.rank || a.order - b.order || a.title.localeCompare(b.title) || a.index - b.index);

  const groups = [];
  for (const result of ranked) {
    let group = groups.find((candidate) => candidate.scope === result.scope);
    if (!group) {
      group = { scope: result.scope, best: result.rank, total: 0, results: [] };
      groups.push(group);
    }
    group.total += 1;
    if (group.results.length < limit) group.results.push(result);
  }
  // `ranked` is already best first, so each group was created at its best result; a stable sort
  // keeps registration order between groups whose best matches tie.
  return { query, groups, errors };
}
