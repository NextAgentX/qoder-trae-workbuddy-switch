import { describe, expect, it } from "vitest";

import { assessBackupPassword } from "@/lib/backup-password-strength";

describe("assessBackupPassword", () => {
  it("空口令判弱且不满足闸门", () => {
    const result = assessBackupPassword("   ");
    expect(result.score).toBe(0);
    expect(result.strong).toBe(false);
  });

  it("短口令 / 单类别不满足闸门", () => {
    expect(assessBackupPassword("abc").strong).toBe(false);
    expect(assessBackupPassword("abcdefgh").strong).toBe(false);
    expect(assessBackupPassword("12345678").strong).toBe(false);
  });

  it("长度 ≥8 且两类字符判强", () => {
    const result = assessBackupPassword("buddy2026");
    expect(result.strong).toBe(true);
    expect(result.score).toBeGreaterThanOrEqual(2);
  });

  it("长口令多类别判很强", () => {
    const result = assessBackupPassword("Buddy-2026!xQw");
    expect(result.strong).toBe(true);
    expect(result.score).toBe(3);
  });

  it("标签键与档位对齐", () => {
    expect(assessBackupPassword("").labelKey).toBe("backup.encrypted.strength.weak");
    expect(assessBackupPassword("buddy2026").labelKey).toBe("backup.encrypted.strength.strong");
  });
});
