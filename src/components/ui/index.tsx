import { ChevronRight, CircleHelp, Ellipsis, X } from 'lucide-react';
import { useEffect, useId, useRef, useState, type ButtonHTMLAttributes, type InputHTMLAttributes, type ReactNode } from 'react';

const cx = (...parts: (string | false | undefined)[]) => parts.filter(Boolean).join(' ');

/** 卡片网格：窗口再窄也只会变成一列，不会撑出横向滚动条 */
export const CARD_GRID = 'grid grid-cols-[repeat(auto-fill,minmax(min(100%,340px),1fr))] gap-3';

export function Card({ children, className }: { children: ReactNode; className?: string }) {
  return <section className={cx('min-w-0 rounded-2xl bg-surface-low p-4', className)}>{children}</section>;
}

export function CardTitle({ icon, children, extra }: { icon?: ReactNode; children: ReactNode; extra?: ReactNode }) {
  return (
    <header className="mb-3 flex min-h-7 items-center gap-2">
      {icon && <span className="text-primary">{icon}</span>}
      <h2 className="text-[13px] font-semibold">{children}</h2>
      {extra && <div className="ml-auto flex items-center gap-2">{extra}</div>}
    </header>
  );
}

/** 正面只放结论，解释收在问号里；悬停或键盘聚焦时出现 */
export function Tip({ children, align = 'center' }: { children: ReactNode; align?: 'left' | 'center' | 'right' }) {
  const id = useId();
  const side = { left: 'left-0', center: 'left-1/2 -translate-x-1/2', right: 'right-0' }[align];
  return (
    <span className="group/tip relative inline-flex">
      <button type="button" aria-label="说明" aria-describedby={id} className="grid size-4 place-items-center rounded-full text-muted opacity-70 transition hover:opacity-100">
        <CircleHelp size={12} />
      </button>
      <span
        id={id}
        role="tooltip"
        className={cx(
          'pointer-events-none invisible absolute top-full z-30 mt-1.5 w-max max-w-60 whitespace-normal rounded-xl bg-on-surface px-3 py-2 text-left text-[11px] font-normal leading-relaxed text-surface opacity-0 shadow-lg transition-opacity group-focus-within/tip:visible group-focus-within/tip:opacity-100 group-hover/tip:visible group-hover/tip:opacity-100',
          side,
        )}
      >
        {children}
      </span>
    </span>
  );
}

export function Disclosure({ summary, extra, children }: { summary: ReactNode; extra?: ReactNode; children: ReactNode }) {
  return (
    <details className="group/fold">
      <summary className="flex min-h-7 cursor-pointer list-none items-center gap-2 rounded-lg [&::-webkit-details-marker]:hidden">
        <ChevronRight size={14} className="shrink-0 text-muted transition-transform group-open/fold:rotate-90" />
        {summary}
        {extra && <span className="ml-auto text-[11px] text-muted">{extra}</span>}
      </summary>
      {children}
    </details>
  );
}

type Variant = 'filled' | 'tonal' | 'text' | 'danger';

const VARIANTS: Record<Variant, string> = {
  filled: 'bg-primary text-on-primary hover:opacity-90',
  tonal: 'bg-secondary-container text-on-secondary-container hover:brightness-95 dark:hover:brightness-110',
  text: 'text-primary hover:bg-primary/10',
  danger: 'text-error hover:bg-error/10',
};

export function Button({
  variant = 'tonal',
  className,
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: Variant }) {
  return (
    <button
      type="button"
      className={cx(
        'inline-flex h-8 shrink-0 items-center justify-center gap-1.5 rounded-full px-3.5 text-xs font-medium transition disabled:pointer-events-none disabled:opacity-40',
        VARIANTS[variant],
        className,
      )}
      {...rest}
    />
  );
}

export function IconButton({ label, className, ...rest }: ButtonHTMLAttributes<HTMLButtonElement> & { label: string }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      className={cx('grid size-8 shrink-0 place-items-center rounded-full text-muted transition hover:bg-surface-high hover:text-on-surface disabled:opacity-40', className)}
      {...rest}
    />
  );
}

export function Segmented<T extends string>({
  value,
  options,
  onChange,
  label,
  disabled,
}: {
  /** 为空表示一个都没选中 */
  value: T | null;
  options: { value: T; label: ReactNode; hint?: string }[];
  onChange: (v: T) => void;
  label: string;
  disabled?: boolean;
}) {
  return (
    <div role="radiogroup" aria-label={label} className="inline-flex max-w-full shrink-0 flex-wrap rounded-2xl bg-surface-mid p-0.5">
      {options.map((o) => (
        <span key={o.value} className="group/opt relative inline-flex">
          <button
            type="button"
            role="radio"
            aria-checked={o.value === value}
            disabled={disabled}
            onClick={() => o.value !== value && onChange(o.value)}
            className={cx(
              'inline-flex h-7 items-center gap-1.5 whitespace-nowrap rounded-full px-3 text-xs font-medium transition disabled:opacity-40',
              o.value === value ? 'bg-primary-container text-on-primary-container shadow-sm' : 'text-muted hover:text-on-surface',
            )}
          >
            {o.label}
          </button>
          {o.hint && (
            <span
              role="tooltip"
              className="pointer-events-none invisible absolute bottom-full right-0 z-40 mb-1.5 w-max max-w-52 whitespace-normal rounded-xl bg-on-surface px-2.5 py-1.5 text-left text-[11px] font-normal leading-relaxed text-surface opacity-0 shadow-lg transition-opacity delay-150 group-focus-within/opt:visible group-focus-within/opt:opacity-100 group-hover/opt:visible group-hover/opt:opacity-100"
            >
              {o.hint}
            </span>
          )}
        </span>
      ))}
    </div>
  );
}

export function Switch({ checked, onChange, label, disabled }: { checked: boolean; onChange: (v: boolean) => void; label: string; disabled?: boolean }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      title={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cx(
        'relative h-6 w-10 shrink-0 rounded-full border transition disabled:opacity-40',
        checked ? 'border-primary bg-primary' : 'border-outline bg-surface-high',
      )}
    >
      <span
        className={cx(
          'absolute top-1/2 -translate-y-1/2 rounded-full transition-all',
          checked ? 'left-[19px] size-4 bg-on-primary' : 'left-1.5 size-3 bg-muted',
        )}
      />
    </button>
  );
}

export interface MenuItem {
  label: string;
  icon: ReactNode;
  onSelect: () => void;
  disabled?: boolean;
  danger?: boolean;
}

/** 不常用的操作收在「···」里。向上展开，盖在卡片自己身上，不会被页面底部裁掉 */
export function Menu({ label, items }: { label: string; items: MenuItem[] }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => !root.current?.contains(e.target as Node) && setOpen(false);
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false);
    window.addEventListener('pointerdown', onDown);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('pointerdown', onDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [open]);
  return (
    <div ref={root} className="relative">
      <IconButton label={label} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Ellipsis size={16} />
      </IconButton>
      {open && (
        <div role="menu" className="absolute bottom-full right-0 z-20 mb-1 w-max min-w-36 rounded-2xl border border-outline/50 bg-surface p-1 shadow-xl">
          {items.map((item) => (
            <button
              key={item.label}
              type="button"
              role="menuitem"
              disabled={item.disabled}
              onClick={() => {
                setOpen(false);
                item.onSelect();
              }}
              className={cx(
                'flex h-8 w-full items-center gap-2 whitespace-nowrap rounded-xl px-3 text-xs transition disabled:opacity-40',
                item.danger ? 'text-error hover:bg-error/10' : 'hover:bg-surface-high',
              )}
            >
              {item.icon}
              {item.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

type Tone = 'neutral' | 'ok' | 'warn' | 'error' | 'primary';

const TONES: Record<Tone, string> = {
  neutral: 'bg-surface-high text-muted',
  ok: 'bg-ok-container text-ok',
  warn: 'bg-warn-container text-warn',
  error: 'bg-error-container text-error',
  primary: 'bg-primary-container text-on-primary-container',
};

export function Chip({ tone = 'neutral', children, title }: { tone?: Tone; children: ReactNode; title?: string }) {
  return (
    <span title={title} className={cx('inline-flex h-5 shrink-0 items-center gap-1 whitespace-nowrap rounded-full px-2 text-[11px] font-medium', TONES[tone])}>
      {children}
    </span>
  );
}

export function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <label className="block">
      <span className="mb-1 block text-xs font-medium text-muted">{label}</span>
      {children}
      {hint && <span className="mt-1 block text-[11px] text-muted">{hint}</span>}
    </label>
  );
}

const INPUT = 'w-full rounded-xl border border-outline bg-surface px-3 text-[13px] outline-none transition focus:border-primary';

export const Input = ({ className, ...rest }: InputHTMLAttributes<HTMLInputElement>) => (
  <input spellCheck={false} autoComplete="off" className={cx(INPUT, 'h-9', className)} {...rest} />
);

export const TextArea = ({ value, onChange, rows = 3, placeholder }: { value: string; onChange: (v: string) => void; rows?: number; placeholder?: string }) => (
  <textarea
    spellCheck={false}
    rows={rows}
    placeholder={placeholder}
    value={value}
    onChange={(e) => onChange(e.target.value)}
    className={cx(INPUT, 'py-2 font-mono text-xs')}
  />
);

export function Dialog({ title, onClose, children, footer, wide }: { title: string; onClose: () => void; children: ReactNode; footer?: ReactNode; wide?: boolean }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const el = ref.current;
    el?.showModal();
    return () => el?.close();
  }, []);
  return (
    <dialog
      ref={ref}
      aria-label={title}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      className={cx(
        'm-auto flex max-h-[84vh] flex-col overflow-hidden rounded-3xl bg-surface-mid p-0 text-on-surface shadow-2xl',
        wide ? 'w-[min(860px,92vw)]' : 'w-[min(540px,92vw)]',
      )}
    >
      <header className="flex items-center gap-3 px-6 pb-3 pt-5">
        <h2 className="text-base font-semibold">{title}</h2>
        <IconButton label="关闭" className="ml-auto" onClick={onClose}>
          <X size={16} />
        </IconButton>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto px-6 pb-4">{children}</div>
      {footer && <footer className="flex items-center justify-end gap-2 px-6 py-4">{footer}</footer>}
    </dialog>
  );
}

export function Confirm({ title, action, cancel = '取消', children, onConfirm, onClose }: { title: string; action: string; cancel?: string; children: ReactNode; onConfirm: () => void; onClose: () => void }) {
  return (
    <Dialog
      title={title}
      onClose={onClose}
      footer={
        <>
          <Button variant="text" onClick={onClose}>
            {cancel}
          </Button>
          <Button
            variant="danger"
            onClick={() => {
              onConfirm();
              onClose();
            }}
          >
            {action}
          </Button>
        </>
      }
    >
      <p className="text-muted">{children}</p>
    </Dialog>
  );
}

/** `fill`：内容自己管滚动，用于左右分栏的页面 */
export function Page({ title, subtitle, actions, fill, children }: { title: string; subtitle?: ReactNode; actions?: ReactNode; fill?: boolean; children: ReactNode }) {
  return (
    <div className="flex h-full flex-col">
      <header data-tauri-drag-region className="flex min-h-[68px] flex-wrap items-center gap-x-4 gap-y-2 px-6 pb-3 pt-5">
        <div data-tauri-drag-region className="pointer-events-none min-w-0">
          <h1 className="text-xl font-semibold tracking-tight">{title}</h1>
          {subtitle && <p className="text-xs text-muted">{subtitle}</p>}
        </div>
        {actions && <div className="ml-auto flex min-w-0 flex-wrap items-center justify-end gap-2">{actions}</div>}
      </header>
      <div className={cx('min-h-0 flex-1 px-6', fill ? 'pb-5' : 'overflow-y-auto overflow-x-hidden pb-8')}>{children}</div>
    </div>
  );
}

export function Notice({ tone, children, action }: { tone: 'warn' | 'error' | 'neutral'; children: ReactNode; action?: ReactNode }) {
  const tones = { warn: 'bg-warn-container text-warn', error: 'bg-error-container text-error', neutral: 'bg-surface-mid text-muted' };
  return (
    <div className={cx('flex items-center gap-3 rounded-2xl px-4 py-2.5 text-xs', tones[tone])}>
      <div className="selectable min-w-0 flex-1">{children}</div>
      {action}
    </div>
  );
}

export const Empty = ({ children }: { children: ReactNode }) => <div className="grid h-full min-h-32 place-items-center text-xs text-muted">{children}</div>;
