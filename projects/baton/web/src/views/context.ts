import type { Locale } from "../i18n.js";
import type { ThemeChoice } from "../theme.js";

export type ViewId =
  | "overview"
  | "accounts"
  | "providers"
  | "models"
  | "routing"
  | "access"
  | "privacy"
  | "observability"
  | "settings";

export interface ViewContext {
  state: import("../types.js").AppState;
  t: import("../dom.js").Translator;
  locale: Locale;
  theme: ThemeChoice;
  navigate: (view: ViewId) => void;
  setTheme: (choice: ThemeChoice) => void;
  setLocale: (locale: Locale) => void;
  logout: () => Promise<void>;
  refresh: () => Promise<void>;
}
