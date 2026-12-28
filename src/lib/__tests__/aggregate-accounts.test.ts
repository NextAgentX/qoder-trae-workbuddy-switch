import { describe, expect, it } from "vitest";

import type { ExternalCreditAccount, QoderAccountView } from "@/lib/api";
import {
  AGGREGATE_SCOPES,
  aggregateAccountKey,
  aggregateDisplayName,
  aggregateRef,
  aggregateUrgency,
  filterAggregateAccounts,
  groupAggregateAccounts,
  makeAggregateAccount,
  parseAggregateRef,
  platformOfScope,
  sortByUrgency,
  type AggregateAccount,
} from "@/lib/aggregate-accounts";
import { CORE_SCOPES } from "@/lib/scope";

function raccoon(id: string, name: string, state = "ready"): ExternalCreditAccount {
  return {
    id,
    provider: "raccoon",
    name,
    remaining: 120,
    dailyRemaining: 20,
    dailyConsumed: 5,
    updatedAt: null,
    error: null,
    enabled: true,
    state,
  };
}

function qoder(uid: string): AggregateAccount {
  const data = {
    uid,
    nickname: uid,
    hasCredential: true,
    credential: { unrecognized: false },
  } as QoderAccountView;
  return makeAggregateAccount("qoder-cn", "qoder", data);
}

describe("aggregate raccoon scope", () => {
  it("uses a dedicated aggregate scope without widening CORE_SCOPES", () => {
    expect(CORE_SCOPES).toHaveLength(6);
    expect(AGGREGATE_SCOPES).toEqual([...CORE_SCOPES, "raccoon-cn"]);
    expect(platformOfScope("raccoon-cn")).toBe("raccoon");
  });

  it("round-trips raccoon refs with the external account id", () => {
    const item = makeAggregateAccount("raccoon-cn", "raccoon", raccoon("rc-1", "小浣熊一号"));
    expect(item.ref).toBe("raccoon-cn:rc-1");
    expect(aggregateRef(item.scope, aggregateAccountKey(item))).toBe(item.ref);
    expect(parseAggregateRef(item.ref)).toEqual({ scope: "raccoon-cn", key: "rc-1" });
  });

  it("keeps raccoon last in group order and never defaults it to Qoder urgency", () => {
    const ready = makeAggregateAccount("raccoon-cn", "raccoon", raccoon("r2", "二号", "ready"));
    const login = makeAggregateAccount("raccoon-cn", "raccoon", raccoon("r1", "一号", "needs_login"));
    const groups = groupAggregateAccounts([login, ready, qoder("q1")]);
    expect(groups.map((group) => group.scope)).toEqual(["qoder-cn", "raccoon-cn"]);
    expect(aggregateUrgency(ready)).toBe(4);
    expect(aggregateUrgency(login)).toBe(0);
    expect(sortByUrgency([ready, login]).map(aggregateAccountKey)).toEqual(["r1", "r2"]);
  });

  it("searches raccoon names, ids and provider labels", () => {
    const item = makeAggregateAccount("raccoon-cn", "raccoon", raccoon("raccoon-special-42", "SenseTime Test"));
    expect(aggregateDisplayName(item)).toBe("SenseTime Test");
    expect(filterAggregateAccounts([item], null, "sensetime")).toEqual([item]);
    expect(filterAggregateAccounts([item], null, "SPECIAL-42")).toEqual([item]);
    expect(filterAggregateAccounts([item], null, "raccoon")).toEqual([item]);
  });

  it("rejects non-aggregate scopes and malformed refs fail-closed", () => {
    for (const ref of ["doubao-cn:d1", "minimax-cn:m1", "aggregate:a1", "raccoon-cn:", ":id", "wb-cn"]) {
      expect(parseAggregateRef(ref)).toBeNull();
    }
  });
});
