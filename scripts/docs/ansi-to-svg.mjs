#!/usr/bin/env node
// Convert a captured terminal frame (ANSI SGR) into a static SVG screenshot.
//
// Capture a frame at a fixed PTY size, then convert it:
//
//   script -qec "stty cols 120 rows 32; capy --help" /dev/null > /tmp/capy-help.ansi
//   node scripts/docs/ansi-to-svg.mjs --in /tmp/capy-help.ansi --out docs/assets/cli-help.svg
//
// The output uses a monospace stack of fonts already present on the reader's
// machine, the real xterm 256-color palette, and no external assets.

import { readFileSync, writeFileSync } from "node:fs";
import process from "node:process";

const FONT_SIZE = 13;
const CHAR_WIDTH = FONT_SIZE * 0.6;
const LINE_HEIGHT = FONT_SIZE * 1.45;
const PADDING = 18;
const RADIUS = 8;
const DEFAULT_FG = "#c9d1d9";
const DEFAULT_BG = "#12141a";

const BASE16 = [
  "#000000", "#cd3131", "#0dbc79", "#e5e510", "#2472c8", "#bc3fbc", "#11a8cd", "#e5e5e5",
  "#666666", "#f14c4c", "#23d18b", "#f5f543", "#3b8eea", "#d670d6", "#29b8db", "#ffffff",
];

const hex2 = (n) => Math.max(0, Math.min(255, Math.round(n))).toString(16).padStart(2, "0");

function rgb(r, g, b) {
  return `#${hex2(r)}${hex2(g)}${hex2(b)}`;
}

// xterm 256-color palette: 16 base colors, a 6x6x6 cube, then 24 grays.
function color256(n) {
  if (n < 16) return BASE16[n];
  if (n < 232) {
    const i = n - 16;
    const steps = [Math.floor(i / 36), Math.floor((i % 36) / 6), i % 6];
    return rgb(...steps.map((s) => (s === 0 ? 0 : 55 + s * 40)));
  }
  const gray = 8 + (n - 232) * 10;
  return rgb(gray, gray, gray);
}

function xml(text) {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

// Parses SGR escape sequences into per-character style runs, one array per line.
export function parseAnsi(input) {
  const lines = [[]];
  let style = { fg: null, bg: null, bold: false, dim: false, italic: false, underline: false, inverse: false };
  let i = 0;

  const push = (ch) => {
    const line = lines.at(-1);
    const last = line.at(-1);
    if (last && sameStyle(last.style, style)) last.text += ch;
    else line.push({ text: ch, style: { ...style } });
  };

  while (i < input.length) {
    const ch = input[i];
    if (ch === "\x1b") {
      if (input[i + 1] === "[") {
        const csi = input.slice(i + 2).match(/^([0-9;]*)([A-Za-z])/);
        if (!csi) {
          i = input.length;
          continue;
        }
        if (csi[2] === "m") style = applySgr(style, csi[1]);
        // Non-SGR CSI (cursor moves, mode sets) is dropped with its sequence.
        i += 2 + csi[1].length + 1;
        continue;
      }
      if (input[i + 1] === "]") {
        // OSC (window title, hyperlinks): drop through BEL or ST.
        const bel = input.indexOf("\x07", i + 2);
        const st = input.indexOf("\x1b\\", i + 2);
        const end = bel === -1 ? st : st === -1 ? bel : Math.min(bel, st);
        i = end === -1 ? input.length : end + (end === bel ? 1 : 2);
        continue;
      }
      i += 1;
      continue;
    }
    if (ch === "\r") {
      // A CRLF line ending is just a newline; a bare CR rewrites the line.
      if (input[i + 1] !== "\n") lines.at(-1).length = 0;
      i += 1;
      continue;
    }
    if (ch === "\n") {
      lines.push([]);
      i += 1;
      continue;
    }
    if (ch === "\t") {
      const col = lines.at(-1).reduce((n, run) => n + run.text.length, 0);
      for (let pad = 8 - (col % 8); pad > 0; pad -= 1) push(" ");
      i += 1;
      continue;
    }
    if (ch < " " || ch === "\x7f") {
      i += 1;
      continue;
    }
    push(ch);
    i += 1;
  }

  while (lines.length > 1 && lines.at(-1).length === 0) lines.pop();
  return lines;
}

function sameStyle(a, b) {
  return JSON.stringify(a) === JSON.stringify(b);
}

function applySgr(style, params) {
  const codes = params === "" ? [0] : params.split(";").map((p) => Number.parseInt(p || "0", 10));
  const next = { ...style };
  for (let j = 0; j < codes.length; j += 1) {
    const code = codes[j];
    if (code === 0) Object.assign(next, { fg: null, bg: null, bold: false, dim: false, italic: false, underline: false, inverse: false });
    else if (code === 1) next.bold = true;
    else if (code === 2) next.dim = true;
    else if (code === 3) next.italic = true;
    else if (code === 4) next.underline = true;
    else if (code === 7) next.inverse = true;
    else if (code === 22) next.bold = next.dim = false;
    else if (code === 23) next.italic = false;
    else if (code === 24) next.underline = false;
    else if (code === 27) next.inverse = false;
    else if (code >= 30 && code <= 37) next.fg = BASE16[code - 30];
    else if (code === 39) next.fg = null;
    else if (code >= 40 && code <= 47) next.bg = BASE16[code - 40];
    else if (code === 49) next.bg = null;
    else if (code >= 90 && code <= 97) next.fg = BASE16[code - 90 + 8];
    else if (code >= 100 && code <= 107) next.bg = BASE16[code - 100 + 8];
    else if (code === 38 || code === 48) {
      const target = code === 38 ? "fg" : "bg";
      if (codes[j + 1] === 5) {
        next[target] = color256(codes[j + 2]);
        j += 2;
      } else if (codes[j + 1] === 2) {
        next[target] = rgb(codes[j + 2], codes[j + 3], codes[j + 4]);
        j += 4;
      }
    }
  }
  return next;
}

export function renderSvg(lines, { cols, title } = {}) {
  const width = Math.max(cols ?? 0, ...lines.map((line) => line.reduce((n, run) => n + run.text.length, 0)));
  const height = lines.length;
  const svgWidth = Math.round(width * CHAR_WIDTH + PADDING * 2);
  const svgHeight = Math.round(height * LINE_HEIGHT + PADDING * 2);

  const parts = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${svgWidth}" height="${svgHeight}" viewBox="0 0 ${svgWidth} ${svgHeight}" role="img"${title ? ` aria-label="${xml(title)}"` : ""}>`,
    `  <rect width="${svgWidth}" height="${svgHeight}" rx="${RADIUS}" fill="${DEFAULT_BG}"/>`,
    `  <g font-family="ui-monospace, SFMono-Regular, 'SF Mono', Menlo, Consolas, 'Liberation Mono', monospace" font-size="${FONT_SIZE}" xml:space="preserve">`,
  ];

  lines.forEach((line, row) => {
    const y = PADDING + row * LINE_HEIGHT + FONT_SIZE;
    let col = 0;
    for (const run of line) {
      const len = run.text.length;
      const style = run.style;
      const fg = style.inverse ? style.bg ?? DEFAULT_BG : style.fg ?? DEFAULT_FG;
      const bg = style.inverse ? style.fg ?? DEFAULT_FG : style.bg;
      if (bg) {
        parts.push(
          `    <rect x="${(PADDING + col * CHAR_WIDTH).toFixed(1)}" y="${(y - FONT_SIZE).toFixed(1)}" width="${(len * CHAR_WIDTH).toFixed(1)}" height="${LINE_HEIGHT.toFixed(1)}" fill="${bg}"/>`,
        );
      }
      const attrs = [
        `x="${(PADDING + col * CHAR_WIDTH).toFixed(1)}"`,
        `y="${y.toFixed(1)}"`,
        `fill="${fg}"`,
        style.bold ? 'font-weight="bold"' : null,
        style.italic ? 'font-style="italic"' : null,
        style.underline ? 'text-decoration="underline"' : null,
        style.dim ? 'opacity="0.65"' : null,
      ].filter(Boolean);
      parts.push(`    <text ${attrs.join(" ")}>${xml(run.text)}</text>`);
      col += len;
    }
  });

  parts.push("  </g>", "</svg>", "");
  return parts.join("\n");
}

function selfCheck() {
  const lines = parseAnsi("\x1b[1;32mok\x1b[0m plain \x1b[38;5;196mred\x1b[0m\r\n");
  if (lines.length !== 1 || lines[0].length !== 3) throw new Error("unexpected run splitting");
  if (lines[0][0].style.bold !== true || lines[0][0].style.fg !== BASE16[2]) throw new Error("SGR 1;32 not applied");
  if (lines[0][2].style.fg !== "#ff0000") throw new Error("256-color palette mismatch");
  const svg = renderSvg(lines, { cols: 20, title: "self-check" });
  if (!svg.includes(">ok<") || !svg.includes(">red<")) throw new Error("text missing from SVG");
  console.log("self-check ok");
}

function main() {
  const args = process.argv.slice(2);
  const opts = {};
  for (let i = 0; i < args.length; i += 1) {
    const key = args[i];
    if (key === "--self-check") opts.selfCheck = true;
    else if (key === "--in") opts.in = args[++i];
    else if (key === "--out") opts.out = args[++i];
    else if (key === "--cols") opts.cols = Number.parseInt(args[++i], 10);
    else if (key === "--title") opts.title = args[++i];
    else throw new Error(`unknown argument: ${key}`);
  }

  if (opts.selfCheck) {
    selfCheck();
    return;
  }

  const input = opts.in ? readFileSync(opts.in, "utf8") : readFileSync(0, "utf8");
  const svg = renderSvg(parseAnsi(input), opts);
  if (opts.out) writeFileSync(opts.out, svg);
  else process.stdout.write(svg);
}

if (import.meta.url === `file://${process.argv[1]}`) main();
