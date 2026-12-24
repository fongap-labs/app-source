import { createIcon, type IconName } from "./icons.js";

export type Child = Node | string | number | null | undefined;
export type Translator = (key: string, params?: Record<string, string | number>) => string;

export function clear(node: Element): void {
  while (node.firstChild) node.removeChild(node.firstChild);
}

export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
  children?: Child | Child[],
  attrs?: Record<string, string>,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (attrs) {
    for (const [name, value] of Object.entries(attrs)) node.setAttribute(name, value);
  }
  appendChildren(node, children);
  return node;
}

export function appendChildren(node: Element, children?: Child | Child[]): void {
  if (children === undefined || children === null) return;
  const list = Array.isArray(children) ? children : [children];
  for (const child of list) {
    if (child === undefined || child === null) continue;
    if (typeof child === "string" || typeof child === "number") {
      node.append(document.createTextNode(String(child)));
    } else {
      node.append(child);
    }
  }
}

export function button(
  label: string,
  options: {
    variant?: "primary" | "default" | "ghost" | "danger";
    icon?: IconName;
    type?: "button" | "submit";
    onClick?: () => void;
    disabled?: boolean;
    ariaLabel?: string;
    title?: string;
  } = {},
): HTMLButtonElement {
  const node = document.createElement("button");
  node.type = options.type ?? "button";
  node.className = `btn ${options.variant ?? "default"}`;
  if (options.icon) node.append(createIcon(options.icon));
  node.append(document.createTextNode(label));
  if (options.onClick) node.addEventListener("click", options.onClick);
  if (options.disabled) node.disabled = true;
  if (options.ariaLabel) node.setAttribute("aria-label", options.ariaLabel);
  if (options.title) node.title = options.title;
  return node;
}

export function badge(
  text: string,
  kind: "ok" | "warn" | "danger" | "neutral" | "info",
): HTMLSpanElement {
  const node = el("span", `badge badge-${kind}`);
  node.append(el("span", "badge-shape", undefined, { "aria-hidden": "true" }));
  node.append(document.createTextNode(text));
  return node;
}

export function chip(text: string): HTMLSpanElement {
  return el("span", "chip", text);
}

export function card(title: string, children?: Child | Child[], className = ""): HTMLElement {
  const node = el("section", `card ${className}`.trim());
  node.append(el("h2", "card-title", title));
  appendChildren(node, children);
  return node;
}

export function pageHeader(
  eyebrow: string,
  title: string,
  description: string,
  actions?: Child[],
): HTMLElement {
  const head = el("header", "page-header");
  const text = el("div", "page-header-text");
  if (eyebrow) text.append(el("span", "eyebrow", eyebrow));
  const heading = el("h1", "page-title", title, { tabindex: "-1" });
  text.append(heading);
  text.append(el("p", "page-description", description));
  head.append(text);
  if (actions && actions.length > 0) {
    const actionRow = el("div", "page-actions");
    appendChildren(actionRow, actions);
    head.append(actionRow);
  }
  return head;
}

export function emptyState(text: string): HTMLElement {
  return el("div", "empty-state", text);
}

export function statCard(label: string, value: string, hint?: string): HTMLElement {
  const node = el("article", "card stat-card");
  node.append(el("span", "stat-label", label));
  node.append(el("strong", "stat-value", value));
  if (hint) node.append(el("span", "stat-hint", hint));
  return node;
}

export function fieldLabel(text: string, forId: string): HTMLLabelElement {
  const label = el("label", "field-label", text);
  label.htmlFor = forId;
  return label;
}

export function errorText(): HTMLParagraphElement {
  const node = el("p", "form-error", undefined, { role: "alert", hidden: "" });
  return node;
}

export function showError(node: Element, message: string): void {
  node.textContent = message;
  if (message) node.removeAttribute("hidden");
  else node.setAttribute("hidden", "");
}

export async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {}
  return false;
}

export function setButtonLabel(node: HTMLButtonElement, label: string): void {
  const textNode = Array.from(node.childNodes).find((child) => child.nodeType === Node.TEXT_NODE);
  if (textNode) textNode.textContent = label;
  else node.append(document.createTextNode(label));
}

export function copyButton(
  label: string,
  getText: () => string,
  labels: { copied: string; failed: string },
): HTMLButtonElement {
  const original = label;
  let timer: number | undefined;
  const node = button(label, { variant: "default", icon: "copy" });
  node.addEventListener("click", async () => {
    const text = getText();
    const ok = text.length > 0 && (await copyText(text));
    const textNode = Array.from(node.childNodes).find((child) => child.nodeType === Node.TEXT_NODE);
    if (textNode) textNode.textContent = ok ? labels.copied : labels.failed;
    if (timer !== undefined) window.clearTimeout(timer);
    timer = window.setTimeout(() => {
      if (textNode) textNode.textContent = original;
    }, 1500);
  });
  return node;
}

export function dl(rows: Array<[string, Child | Child[]]>): HTMLElement {
  const list = el("dl", "facts");
  for (const [label, value] of rows) {
    const row = el("div", "fact-row");
    row.append(el("dt", undefined, label));
    const dd = el("dd");
    appendChildren(dd, value);
    row.append(dd);
    list.append(row);
  }
  return list;
}

export function translateError(t: Translator, code: string): string {
  return t(`errors.${code}`, {});
}
