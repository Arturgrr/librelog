import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { convertFileSrc } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type { ReactNode } from "react";

import type { Backdrop } from "@anlg/plugin-capture";
import { Image } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { cn } from "@anlg/utils";

import {
  ASPECTS,
  BACKDROP_START,
  cssBackground,
  GRADIENTS,
  hasBackdrop,
  NO_BACKDROP,
  PLAIN,
} from "./layout";

export function PanelSection({
  title,
  children,
}: {
  title: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="flex flex-col gap-2">
      <h3 className="text-muted-foreground text-xs font-medium">{title}</h3>
      {children}
    </section>
  );
}

/** A slider; `onChange` runs while it moves and `onDone` when it is let go. */
export function PanelSlider({
  label,
  value,
  min = 0,
  max,
  step = 0.01,
  format,
  onChange,
  onDone,
}: {
  label: string;
  value: number;
  min?: number;
  max: number;
  step?: number;
  format: (value: number) => string;
  onChange: (value: number) => void;
  onDone?: () => void;
}) {
  return (
    <label className="flex flex-col gap-1">
      <span className="text-foreground flex justify-between text-xs">
        {label}
        <span className="text-muted-foreground tabular-nums">
          {format(value)}
        </span>
      </span>
      <input
        type="range"
        className="accent-foreground w-full"
        min={min}
        max={max}
        step={step}
        value={value}
        onChange={(event) => onChange(Number(event.target.value))}
        onPointerUp={onDone}
        onKeyUp={onDone}
        onBlur={onDone}
      />
    </label>
  );
}

function Swatch({
  background,
  label,
  selected,
  onClick,
}: {
  background: string;
  label: string;
  selected: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      aria-pressed={selected}
      onClick={onClick}
      className={cn([
        "aspect-square w-full cursor-pointer rounded-md",
        "shadow-[inset_0_0_0_1px_rgb(0_0_0/0.12)]",
        "focus-visible:outline-ring focus-visible:outline-2",
        selected &&
          "ring-foreground ring-offset-background ring-2 ring-offset-2",
      ])}
      style={{ background }}
    />
  );
}

/**
 * The background around a picture or a recording. Changes made while a
 * slider moves go to `onChange`; `onDone` ends the step that undo takes back.
 */
export function BackdropPanel({
  backdrop,
  aspect,
  onChange,
  onDone,
}: {
  backdrop: Backdrop;
  aspect: string;
  onChange: (change: { backdrop?: Backdrop; aspect?: string }) => void;
  onDone: () => void;
}) {
  const { t } = useLingui();
  const on = hasBackdrop(backdrop);
  const set = (patch: Partial<Backdrop>) =>
    onChange({
      backdrop: {
        ...(on ? backdrop : { ...NO_BACKDROP, ...BACKDROP_START }),
        ...patch,
      },
    });
  const pick = (patch: Partial<Backdrop>) => {
    set(patch);
    onDone();
  };
  const choose = useMutation({
    mutationFn: async () => {
      const path = await open({
        title: t`Choose a background picture`,
        multiple: false,
        directory: false,
        filters: [
          { name: t`Pictures`, extensions: ["png", "jpg", "jpeg", "webp"] },
        ],
      });
      if (path) pick({ image: path, colors: [] });
    },
  });
  const same = (colors: string[]) =>
    !backdrop.image && backdrop.colors.join() === colors.join();
  const percent = (value: number) => `${Math.round(value * 100)}%`;

  return (
    <div className="flex flex-col gap-5">
      <PanelSection title={<Trans>Shape</Trans>}>
        <Select
          value={aspect || "auto"}
          onValueChange={(next) => {
            onChange({ aspect: next });
            onDone();
          }}
        >
          <SelectTrigger aria-label={t`Shape`} className="w-full">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {ASPECTS.map((value) => (
              <SelectItem key={value} value={value}>
                {value === "auto" ? t`Original` : value}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        {!on && aspect && aspect !== "auto" && (
          <p className="text-muted-foreground text-xs">
            <Trans>The space around it shows the background you pick.</Trans>
          </p>
        )}
      </PanelSection>
      <PanelSection title={<Trans>Background</Trans>}>
        <div className="grid grid-cols-2 gap-2">
          <Button
            variant="outline"
            size="sm"
            aria-pressed={!on}
            disabled={!on}
            onClick={() => {
              onChange({ backdrop: NO_BACKDROP });
              onDone();
            }}
          >
            <Trans>None</Trans>
          </Button>
          <Button
            variant="outline"
            size="sm"
            disabled={choose.isPending}
            onClick={() => choose.mutate()}
          >
            <Image className="size-3.5" />
            <Trans>Picture…</Trans>
          </Button>
        </div>
        {backdrop.image && (
          <img
            src={convertFileSrc(backdrop.image)}
            alt=""
            className="aspect-video w-full rounded-md object-cover"
          />
        )}
        <div
          role="group"
          aria-label={t`Gradients`}
          className="grid grid-cols-6 gap-2"
        >
          {GRADIENTS.map((colors, index) => (
            <Swatch
              key={colors.join()}
              label={t`Gradient ${index + 1}`}
              background={cssBackground({ colors, angle: 135 })}
              selected={same(colors)}
              onClick={() => pick({ colors, image: null })}
            />
          ))}
        </div>
        <div
          role="group"
          aria-label={t`Colors`}
          className="grid grid-cols-6 gap-2"
        >
          {PLAIN.map((color) => (
            <Swatch
              key={color}
              label={color}
              background={color}
              selected={same([color])}
              onClick={() => pick({ colors: [color], image: null })}
            />
          ))}
          <input
            type="color"
            aria-label={t`Another color`}
            title={t`Another color`}
            className="col-span-2 h-full min-h-7 w-full cursor-pointer rounded-md"
            value={backdrop.colors[0] ?? "#6366f1"}
            onChange={(event) =>
              set({ colors: [event.target.value], image: null })
            }
            onBlur={onDone}
          />
        </div>
        {!backdrop.image && backdrop.colors.length > 1 && (
          <PanelSlider
            label={t`Angle`}
            value={backdrop.angle}
            max={360}
            step={5}
            format={(value) => `${value}°`}
            onChange={(angle) => set({ angle })}
            onDone={onDone}
          />
        )}
      </PanelSection>
      {on && (
        <PanelSection title={<Trans>Frame</Trans>}>
          <PanelSlider
            label={t`Margin`}
            value={backdrop.padding}
            max={0.3}
            format={percent}
            onChange={(padding) => set({ padding })}
            onDone={onDone}
          />
          <PanelSlider
            label={t`Rounded corners`}
            value={backdrop.radius}
            max={0.15}
            step={0.005}
            format={(value) => `${Math.round((value / 0.15) * 100)}%`}
            onChange={(radius) => set({ radius })}
            onDone={onDone}
          />
          <PanelSlider
            label={t`Shadow`}
            value={backdrop.shadow}
            max={1}
            format={percent}
            onChange={(shadow) => set({ shadow })}
            onDone={onDone}
          />
        </PanelSection>
      )}
    </div>
  );
}
