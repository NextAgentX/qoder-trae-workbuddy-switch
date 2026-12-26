// 日期范围选择器（A4 E-2：对照 cc-switch UsageDateRangePicker.tsx 全量移植）。
// today/1d/7d/14d/30d/all 预设 + 自定义月历网格（翻月/今天高亮/禁用/区间选择）、
// 日期与时间精度、开始不能晚于结束的显式错误、最长 30 天约束、结束时间跟随当前时刻。
import { useEffect, useMemo, useState } from "react";
import { CalendarDays, ChevronDown, ChevronLeft, ChevronRight, Check } from "lucide-react";
import type { UsageRangeSelection } from "./types";
import { rangePresetLabel } from "./logic";
import { useOutsideClose } from "./ui-kit";
import {
  endOfTodayTs,
  fmtDate,
  fmtTime,
  fromTs,
  getCalendarDays,
  getDayBoundaryTs,
  isSameDay,
  parseDateInput,
  parseLocalDayStart,
  parseTimeInput,
  resolveCalendarRange,
  setDateKeepTime,
  startOfDay,
  endOfDay,
  toTs,
  validateCustomRange,
  type DraftField,
} from "./usageDateRange";

const PRESETS: Array<UsageRangeSelection["preset"]> = [
  "today",
  "1d",
  "7d",
  "14d",
  "30d",
  "all",
];

export function UsageDateRangePicker({
  selection,
  triggerLabel,
  onApply,
  firstDate,
}: {
  selection: UsageRangeSelection;
  triggerLabel: string;
  onApply: (next: UsageRangeSelection) => void;
  /** 最早用量日期（YYYY-MM-DD）；undefined 表示总览尚未加载完成（确认按钮禁用），null 表示无记录不设下界。 */
  firstDate?: string | null;
}) {
  const [open, setOpen] = useState(false);
  const [draftStart, setDraftStart] = useState(0);
  const [draftEnd, setDraftEnd] = useState(0);
  const [draftLiveEnd, setDraftLiveEnd] = useState(false);
  // 还没动过日期时，选开始日期就当作只看这一天，结束跟着落到当天 23:59:59。
  const [hasEditedCustomDraft, setHasEditedCustomDraft] = useState(false);
  const [displayMonth, setDisplayMonth] = useState<Date>(() => new Date());
  const [error, setError] = useState<string | null>(null);
  // 日期框正在输入时的原始文本：没打完的值不提交，但要原样留在框里；失焦后回到格式化值。
  const [dateText, setDateText] = useState<{ start: string | null; end: string | null }>({
    start: null,
    end: null,
  });
  const [activeField, setActiveField] = useState<DraftField>("start");
  const ref = useOutsideClose<HTMLDivElement>(() => setOpen(false), open);

  const minTs = parseLocalDayStart(firstDate);
  const maxTs = endOfTodayTs();
  const clampTs = (ts: number) => Math.min(Math.max(ts, minTs ?? Number.NEGATIVE_INFINITY), maxTs);
  const calendarDays = useMemo(() => getCalendarDays(displayMonth), [displayMonth]);
  const today = useMemo(() => new Date(), []);
  const weekdayLabels = useMemo(
    () =>
      Array.from({ length: 7 }, (_, i) =>
        new Intl.DateTimeFormat("zh-CN", { weekday: "narrow" }).format(new Date(2024, 0, 7 + i)),
      ),
    [],
  );

  // 「结束时间跟随当前时刻」：每秒把结束草稿推进到当前时刻。
  useEffect(() => {
    if (!open || !draftLiveEnd) return;
    const tick = () => setDraftEnd(Math.floor(Date.now() / 1000));
    tick();
    const id = window.setInterval(tick, 1000);
    return () => window.clearInterval(id);
  }, [open, draftLiveEnd]);

  const openPanel = () => {
    if (open) {
      setOpen(false);
      return;
    }
    const resolved = resolveCalendarRange(selection);
    setDraftStart(resolved.startDate);
    setDraftEnd(resolved.endDate);
    setDraftLiveEnd(selection.preset === "custom" ? !!selection.liveEndTime : false);
    setHasEditedCustomDraft(selection.preset === "custom");
    // 「全部」起点为 0，日历草稿从结束日往前 30 天所在月开始，避免跳到 1970 年。
    setDisplayMonth(startOfDay(fromTs(resolved.startDate)));
    setError(null);
    setDateText({ start: null, end: null });
    setActiveField("start");
    setOpen(true);
  };

  const pickPreset = (preset: UsageRangeSelection["preset"]) => {
    onApply({ preset });
    setOpen(false);
  };

  const handleDateChange = (field: DraftField, raw: string) => {
    const parsed = parseDateInput(raw, field);
    // 完整日期格式化后与原文相同，直接交给 state；草稿只留没打完的值。
    setDateText((prev) => ({ ...prev, [field]: parsed === null ? raw : null }));
    if (parsed === null) return;
    const day = fromTs(parsed);
    setError(null);
    if (field === "start") {
      setDraftStart(parsed);
      if (
        !hasEditedCustomDraft ||
        isSameDay(fromTs(draftStart), fromTs(draftEnd)) ||
        parsed > draftEnd
      ) {
        setDraftEnd(getDayBoundaryTs(day, "end"));
      }
    } else if (parsed < draftStart) {
      setDraftStart(getDayBoundaryTs(day, "start"));
      setDraftEnd(parsed);
    } else {
      setDraftEnd(parsed);
    }
    setHasEditedCustomDraft(true);
    setDisplayMonth(new Date(day.getFullYear(), day.getMonth(), 1));
  };

  const handleTimeChange = (field: DraftField, raw: string) => {
    const base = field === "start" ? draftStart : draftEnd;
    const next = parseTimeInput(base, raw);
    setError(null);
    if (field === "start") setDraftStart(next);
    else setDraftEnd(next);
  };

  const toggleLiveEnd = () => {
    const live = !draftLiveEnd;
    setDraftLiveEnd(live);
    setError(null);
    if (live) {
      setDraftEnd(Math.floor(Date.now() / 1000));
      setActiveField("start");
    }
  };

  const isDayDisabled = (day: Date) => {
    const dayStart = getDayBoundaryTs(day, "start");
    if (minTs !== null && dayStart < minTs) return true;
    return dayStart > maxTs;
  };

  const isDayInRange = (day: Date) => {
    const dayStart = getDayBoundaryTs(day, "start");
    const dayEnd = getDayBoundaryTs(day, "end");
    const rangeStartDay = toTs(startOfDay(fromTs(draftStart)));
    const rangeEndDay = toTs(endOfDay(fromTs(draftEnd)));
    return dayStart >= rangeStartDay && dayEnd <= rangeEndDay;
  };

  const isDayEndpoint = (day: Date) =>
    isSameDay(day, fromTs(draftStart)) || isSameDay(day, fromTs(draftEnd));

  const handleDayClick = (day: Date) => {
    if (isDayDisabled(day)) return;
    setError(null);

    // live 模式下日历只控制开始日期。
    if (draftLiveEnd) {
      const next = clampTs(setDateKeepTime(draftStart, day));
      setDraftStart(next);
      setActiveField("start");
      if (day.getMonth() !== displayMonth.getMonth() || day.getFullYear() !== displayMonth.getFullYear()) {
        setDisplayMonth(new Date(day.getFullYear(), day.getMonth(), 1));
      }
      return;
    }

    const nextTs = clampTs(getDayBoundaryTs(day, activeField));
    if (activeField === "start") {
      setDraftStart(nextTs);
      if (
        !hasEditedCustomDraft ||
        isSameDay(fromTs(draftStart), fromTs(draftEnd)) ||
        nextTs > draftEnd
      ) {
        setDraftEnd(clampTs(getDayBoundaryTs(day, "end")));
      }
      setActiveField("end");
    } else if (nextTs < draftStart) {
      // 结束早于开始：把它当作新的开始，并自动跳到结束字段。
      setDraftStart(clampTs(getDayBoundaryTs(day, "start")));
      setDraftEnd(nextTs);
      setActiveField("end");
    } else {
      setDraftEnd(nextTs);
    }
    setHasEditedCustomDraft(true);

    if (day.getMonth() !== displayMonth.getMonth() || day.getFullYear() !== displayMonth.getFullYear()) {
      setDisplayMonth(new Date(day.getFullYear(), day.getMonth(), 1));
    }
  };

  const shiftMonth = (delta: number) => {
    setDisplayMonth((m) => new Date(m.getFullYear(), m.getMonth() + delta, 1));
  };

  const goToday = () => setDisplayMonth(startOfDay(new Date()));

  const handleApply = () => {
    if (firstDate === undefined) return; // 总览未加载完，确认按钮也处于禁用
    const start = clampTs(draftStart);
    const end = draftLiveEnd ? draftEnd : clampTs(draftEnd);
    const validationError = validateCustomRange(start, end);
    if (validationError) {
      setError(validationError);
      return; // 显式展示错误，不静默关闭
    }
    onApply({
      preset: "custom",
      customStartDate: start,
      customEndDate: end,
      liveEndTime: draftLiveEnd,
    });
    setOpen(false);
  };

  const monthTitle = `${displayMonth.getFullYear()}年${displayMonth.getMonth() + 1}月`;
  const confirmDisabled = firstDate === undefined;

  const renderField = (field: DraftField) => {
    const isActive = activeField === field;
    const isEndLive = field === "end" && draftLiveEnd;
    const ts = field === "start" ? draftStart : draftEnd;
    const label = field === "start" ? "开始时间" : "结束时间";
    return (
      <div
        className={`cc-range-field${isActive ? " active" : ""}${isEndLive ? " is-live" : ""}`}
        onClick={() => {
          if (!isEndLive) setActiveField(field);
        }}
      >
        <div className="cc-range-field-head">
          <span>{label}</span>
          <span className="cc-range-field-date">{isEndLive ? "跟随当前时刻" : fmtDate(ts)}</span>
        </div>
        <div className="cc-range-field-inputs">
          <input
            type="date"
            className="cc-input cc-range-date-input"
            value={dateText[field] ?? fmtDate(ts)}
            min={minTs !== null ? fmtDate(minTs) : undefined}
            max={fmtDate(maxTs)}
            disabled={isEndLive}
            onChange={(e) => handleDateChange(field, e.target.value)}
            onFocus={() => {
              if (!isEndLive) setActiveField(field);
            }}
            onBlur={() => setDateText((prev) => ({ ...prev, [field]: null }))}
            aria-label={`${label}日期`}
          />
          <input
            type="time"
            className="cc-input cc-range-time-input"
            step={60}
            value={fmtTime(ts)}
            disabled={isEndLive}
            onChange={(e) => handleTimeChange(field, e.target.value)}
            onFocus={() => {
              if (!isEndLive) setActiveField(field);
            }}
            aria-label={`${label}时间`}
          />
        </div>
      </div>
    );
  };

  return (
    <div className="cc-range" ref={ref}>
      <button
        type="button"
        className="cc-range-trigger"
        onClick={openPanel}
        aria-haspopup="dialog"
        aria-expanded={open}
        title={`时间范围：${triggerLabel}`}
      >
        <CalendarDays size={14} className="cc-muted-icon" />
        <span className="cc-range-label">{triggerLabel}</span>
        <ChevronDown size={13} className="cc-muted-icon" />
      </button>
      {open ? (
        <div className="cc-popover cc-range-pop cc-range-pop-wide" role="dialog" aria-label="选择日期范围">
          <div className="cc-range-presets">
            {PRESETS.map((p) => (
              <button
                key={p}
                type="button"
                className={`cc-range-preset${selection.preset === p ? " active" : ""}`}
                aria-pressed={selection.preset === p}
                onClick={() => pickPreset(p)}
              >
                {selection.preset === p ? <Check size={12} /> : <span className="cc-check-placeholder" />}
                {rangePresetLabel(p)}
              </button>
            ))}
          </div>

          <div className="cc-range-body">
            <div className="cc-range-fields">
              <p className="cc-range-hint">支持日期与时间，最长 30 天</p>
              {renderField("start")}
              {renderField("end")}

              <label className="cc-check-row">
                <input type="checkbox" checked={draftLiveEnd} onChange={toggleLiveEnd} />
                <span>结束时间跟随当前时刻</span>
              </label>

              {error ? (
                <p className="cc-range-error" role="alert">
                  {error}
                </p>
              ) : null}

              <div className="cc-range-actions">
                <button type="button" className="cc-btn" onClick={() => setOpen(false)}>
                  取消
                </button>
                <button
                  type="button"
                  className="cc-btn primary"
                  onClick={handleApply}
                  disabled={confirmDisabled}
                >
                  确认
                </button>
              </div>
            </div>

            <div className="cc-calendar">
              <div className="cc-cal-nav">
                <button type="button" className="cc-cal-nav-btn" aria-label="上个月" onClick={() => shiftMonth(-1)}>
                  <ChevronLeft size={15} />
                </button>
                <button type="button" className="cc-cal-title" onClick={goToday} title="回到当天">
                  {monthTitle}
                </button>
                <button type="button" className="cc-cal-nav-btn" aria-label="下个月" onClick={() => shiftMonth(1)}>
                  <ChevronRight size={15} />
                </button>
              </div>
              <div className="cc-cal-weekdays">
                {weekdayLabels.map((w, i) => (
                  <span key={i} className="cc-cal-weekday">
                    {w}
                  </span>
                ))}
              </div>
              <div className="cc-cal-grid" role="grid" aria-label="日期选择日历">
                {calendarDays.map((day) => {
                  const disabled = isDayDisabled(day);
                  const inRange = isDayInRange(day);
                  const endpoint = isDayEndpoint(day);
                  const isToday = isSameDay(day, today);
                  const classes = [
                    "cc-cal-day",
                    !isSameDay(day, displayMonth) ? "out-month" : "",
                    isToday ? "today" : "",
                    disabled ? "disabled" : "",
                    inRange ? "in-range" : "",
                    endpoint ? "endpoint" : "",
                  ]
                    .filter(Boolean)
                    .join(" ");
                  return (
                    <button
                      key={day.getTime()}
                      type="button"
                      className={classes}
                      disabled={disabled}
                      aria-label={`${day.getFullYear()}年${day.getMonth() + 1}月${day.getDate()}日`}
                      aria-current={isToday ? "date" : undefined}
                      aria-pressed={endpoint}
                      onClick={() => handleDayClick(day)}
                    >
                      {day.getDate()}
                    </button>
                  );
                })}
              </div>
            </div>
          </div>
        </div>
      ) : null}
    </div>
  );
}
