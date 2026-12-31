import { useEffect, useReducer } from "react";
import { AGGREGATE_FRESH_MS } from "@/lib/use-aggregate-accounts";
import { useCachedResource } from "@/lib/use-cached-resource";
import type { listPlugins, listPlatformManifests } from "@/lib/api";
import type { V4AccountsResult } from "../../useAccountsData";

export function useShellCatalog(loader: typeof listPlugins) {
  return useCachedResource("v4:shell:plugins", loader, { freshMs: AGGREGATE_FRESH_MS });
}

export function useShellManifests(loader: typeof listPlatformManifests) {
  return useCachedResource("v4:shell:manifests", loader, { freshMs: AGGREGATE_FRESH_MS });
}

// Expire even if the store stops updating (e.g. a stalled network request).
export function useFresh(at: number) {
  const [, tick] = useReducer((n: number) => n + 1, 0);
  const expires = at + AGGREGATE_FRESH_MS;
  useEffect(() => {
    const remaining = expires - Date.now();
    if (remaining <= 0 || !at) return;
    const timer = window.setTimeout(tick, remaining + 1);
    return () => window.clearTimeout(timer);
  }, [at, expires]);
  return Boolean(at && Date.now() < expires);
}

export function hasCompleteAccounts(source: V4AccountsResult) {
  return !source.loading && !source.aggregatePending && source.aggregateError == null &&
    source.accountSourceError == null && source.failed?.size === 0;
}

export function useAccountsReady(source: V4AccountsResult) {
  return useFresh(source.aggregateAt) && hasCompleteAccounts(source);
}
