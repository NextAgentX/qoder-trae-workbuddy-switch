import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  isLocale,
  LOCALE_LABELS,
  LOCALES,
  setLocale,
  useLocale,
  type Locale,
} from "@/lib/i18n";

export interface FusionLanguageSwitcherProps {
  /** 透传给触发器的类名（宽度、对齐等由挂载处控制）。 */
  className?: string;
  disabled?: boolean;
  /** 切换完成后的回调（便于挂载处同步后端 `app_prefs.language`）。 */
  onLanguageChange?: (locale: Locale) => void;
}

/**
 * B9 · 8 语言切换器。
 *
 * 仅负责界面语言的本地切换（`setLocale` 写 localStorage + 应用 `<html lang>` + 触发重渲染）；
 * 后端偏好写回由挂载处（设置页）在 `onLanguageChange` 回调里完成。
 */
export function FusionLanguageSwitcher({ className, disabled, onLanguageChange }: FusionLanguageSwitcherProps) {
  const locale = useLocale();

  const onChange = (value: string) => {
    if (!isLocale(value)) return;
    setLocale(value);
    onLanguageChange?.(value);
  };

  return (
    <div className="flex flex-col gap-1.5">
      <Select value={locale} onValueChange={onChange} disabled={disabled}>
        <SelectTrigger
          size="sm"
          className={className}
          aria-label="Interface language"
          data-testid="fusion-language-select"
        >
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {LOCALES.map((option) => (
            <SelectItem key={option} value={option}>
              {LOCALE_LABELS[option]}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      <p
        data-testid="fusion-language-coverage-note"
        className="text-xs text-muted-foreground"
      >
        {locale === "zh" || locale === "zh-TW" ? "中英导航可用，其余六种语言仅部分翻译。" : "Navigation is available in Chinese and English. Six other languages are partially translated."}
      </p>
    </div>
  );
}
