export type IconName =
  | "overview"
  | "providers"
  | "models"
  | "routing"
  | "access"
  | "login"
  | "privacy"
  | "logs"
  | "observability"
  | "settings"
  | "refresh"
  | "logout"
  | "theme"
  | "lock"
  | "copy"
  | "check"
  | "warning"
  | "external"
  | "play"
  | "power"
  | "shield"
  | "server";

const SVG_PREFIX =
  '<svg class="icon" viewBox="0 0 24 24" width="18" height="18" aria-hidden="true" focusable="false"><g fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">';

const PATHS: Record<IconName, string> = {
  overview:
    '<rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/>',
  providers:
    '<rect x="3" y="4" width="18" height="6" rx="2"/><rect x="3" y="14" width="18" height="6" rx="2"/><path d="M7 7h.01M7 17h.01M11 7h5M11 17h5"/>',
  models:
    '<path d="M12 3 21 7.5v9L12 21 3 16.5v-9Z"/><path d="m3 7.5 9 4.5 9-4.5M12 12v9"/>',
  routing:
    '<path d="M4 6h6l4 6h6"/><path d="M4 18h4l3-4.5"/><path d="m17 9 3 3-3 3"/>',
  access:
    '<circle cx="8" cy="15" r="3"/><path d="m10.2 12.8 7.3-7.3"/><path d="m15.5 7.5 2 2"/><path d="m18 5 2 2"/>',
  login:
    '<path d="M12 3.5a4 4 0 0 1 4 4V10H8V7.5a4 4 0 0 1 4-4Z"/><rect x="5" y="10" width="14" height="9" rx="2"/><path d="M12 14v1.5"/>',
  privacy:
    '<path d="M12 3 20 6v5c0 4.5-3.2 7.9-8 10-4.8-2.1-8-5.5-8-10V6Z"/><path d="m9 12 2 2 4-4"/>',
  logs:
    '<path d="M5 5h14M5 10h14M5 15h9M5 20h11"/>',
  observability:
    '<path d="M4 20V10M10 20V4M16 20v-7M22 20H2"/>',
  settings:
    '<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/>',
  refresh:
    '<path d="M20 11a8 8 0 0 0-14.9-4M4 5v4h4"/><path d="M4 13a8 8 0 0 0 14.9 4M20 19v-4h-4"/>',
  logout:
    '<path d="M9 4H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h3"/><path d="m16 8 4 4-4 4M20 12H9"/>',
  theme:
    '<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>',
  lock:
    '<rect x="5" y="10" width="14" height="10" rx="2"/><path d="M8 10V7.5a4 4 0 0 1 8 0V10M12 14v2"/>',
  copy:
    '<rect x="8" y="8" width="11" height="11" rx="2"/><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2"/>',
  check:
    '<path d="m5 12.5 4 4 10-9.5"/>',
  warning:
    '<path d="M12 3.5 21 19H3Z"/><path d="M12 9v4M12 16h.01"/>',
  external:
    '<path d="M13 4h7v7M20 4l-9 9M11 5H6a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2v-5"/>',
  play:
    '<path d="M8 5 19 12 8 19Z"/>',
  power:
    '<path d="M12 3v9"/><path d="M6.2 6.8a8 8 0 1 0 11.6 0"/>',
  shield:
    '<path d="M12 3 20 6v5c0 4.5-3.2 7.9-8 10-4.8-2.1-8-5.5-8-10V6Z"/>',
  server:
    '<rect x="3" y="4" width="18" height="6" rx="2"/><rect x="3" y="14" width="18" height="6" rx="2"/><path d="M7 7h.01M7 17h.01"/>',
};

export function createIcon(name: IconName): HTMLSpanElement {
  const wrapper = document.createElement("span");
  wrapper.className = "icon-wrap";
  wrapper.dataset.icon = name;
  wrapper.innerHTML = `${SVG_PREFIX}${PATHS[name]}</g></svg>`;
  return wrapper;
}
