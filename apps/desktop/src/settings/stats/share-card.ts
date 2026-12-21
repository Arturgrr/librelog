// The shareable insights card: an SVG built only from aggregate figures, so it
// carries no titles, names, app names or text from meetings or dictations.

export const SHARE_CARD_WIDTH = 1200;
export const SHARE_CARD_HEIGHT = 630;

export type ShareCardSection = {
  heading: string;
  metrics: { label: string; value: string }[];
};

function escapeXml(value: string) {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&apos;");
}

function text(
  x: number,
  y: number,
  value: string,
  attrs: { size: number; weight?: number; fill: string },
) {
  return `<text x="${x}" y="${y}" font-size="${attrs.size}" font-weight="${attrs.weight ?? 400}" fill="${attrs.fill}">${escapeXml(value)}</text>`;
}

export function buildShareCardSvg({
  title,
  subtitle,
  sections,
  footer,
}: {
  title: string;
  subtitle: string;
  sections: ShareCardSection[];
  footer: string;
}) {
  const padding = 64;
  const columnWidth = (SHARE_CARD_WIDTH - padding * 2) / 4;
  const parts: string[] = [
    `<rect width="${SHARE_CARD_WIDTH}" height="${SHARE_CARD_HEIGHT}" rx="32" fill="#111113"/>`,
    text(padding, 104, title, { size: 48, weight: 600, fill: "#fafafa" }),
    text(padding, 148, subtitle, { size: 24, fill: "#a1a1aa" }),
  ];

  sections.slice(0, 2).forEach((section, row) => {
    const top = 220 + row * 170;
    parts.push(
      text(padding, top, section.heading.toUpperCase(), {
        size: 18,
        weight: 600,
        fill: "#71717a",
      }),
    );
    section.metrics.slice(0, 4).forEach((metric, column) => {
      const x = padding + column * columnWidth;
      parts.push(
        text(x, top + 64, metric.value, {
          size: 52,
          weight: 600,
          fill: "#fafafa",
        }),
        text(x, top + 100, metric.label, { size: 20, fill: "#a1a1aa" }),
      );
    });
  });

  parts.push(
    text(padding, SHARE_CARD_HEIGHT - 48, footer, {
      size: 20,
      fill: "#71717a",
    }),
  );

  return [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${SHARE_CARD_WIDTH}" height="${SHARE_CARD_HEIGHT}" viewBox="0 0 ${SHARE_CARD_WIDTH} ${SHARE_CARD_HEIGHT}" font-family="Inter, -apple-system, 'Segoe UI', sans-serif">`,
    ...parts,
    "</svg>",
  ].join("");
}

/** Rasterizes the card in the page, for the clipboard; nothing leaves the machine. */
export async function shareCardPng(svg: string): Promise<Blob> {
  const url = URL.createObjectURL(
    new Blob([svg], { type: "image/svg+xml;charset=utf-8" }),
  );
  try {
    const image = new Image();
    image.src = url;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = SHARE_CARD_WIDTH;
    canvas.height = SHARE_CARD_HEIGHT;
    canvas.getContext("2d")?.drawImage(image, 0, 0);
    return await new Promise((resolve, reject) =>
      canvas.toBlob(
        (blob) =>
          blob ? resolve(blob) : reject(new Error("Could not render the card")),
        "image/png",
      ),
    );
  } finally {
    URL.revokeObjectURL(url);
  }
}
