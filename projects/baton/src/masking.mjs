import { randomBytes } from "node:crypto";

const RULES = Object.freeze([
  {
    kind: "PRIVATE_KEY",
    pattern:
      /(?<secret>-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----)/g,
  },
  {
    kind: "BEARER_TOKEN",
    pattern: /(?<prefix>\bBearer\s+)(?<secret>[A-Za-z0-9._~+/=-]{16,})/gi,
  },
  {
    kind: "API_KEY",
    pattern: /(?<secret>\bsk-(?:ant-|proj-)?[A-Za-z0-9_-]{16,}\b)/g,
  },
  {
    kind: "GITHUB_TOKEN",
    pattern: /(?<secret>\bgh[pousr]_[A-Za-z0-9]{20,}\b)/g,
  },
  {
    kind: "AWS_ACCESS_KEY",
    pattern: /(?<secret>\bAKIA[0-9A-Z]{16}\b)/g,
  },
  {
    kind: "GOOGLE_API_KEY",
    pattern: /(?<secret>\bAIza[0-9A-Za-z_-]{30,}\b)/g,
  },
  {
    kind: "SLACK_TOKEN",
    pattern: /(?<secret>\bxox[baprs]-[A-Za-z0-9-]{10,}\b)/g,
  },
  {
    kind: "NPM_TOKEN",
    pattern: /(?<secret>\bnpm_[A-Za-z0-9]{20,}\b)/g,
  },
  {
    kind: "EMAIL",
    pattern: /(?<secret>\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b)/g,
  },
]);

const PLACEHOLDER_PATTERN = /\{\{BATON_[A-Z_]+_[0-9a-f]{8}_\d+\}\}/g;

function assertText(text) {
  if (typeof text !== "string") {
    throw new TypeError("Text must be a string.");
  }
}

export function createMasker() {
  const nonce = randomBytes(4).toString("hex");
  const valueToPlaceholder = new Map();
  const placeholderToValue = new Map();
  const statsByKind = new Map();
  let sequence = 0;

  function placeholderFor(secret, kind) {
    const existing = valueToPlaceholder.get(secret);
    if (existing !== undefined) {
      return existing;
    }
    sequence += 1;
    const placeholder = `{{BATON_${kind}_${nonce}_${sequence}}}`;
    valueToPlaceholder.set(secret, placeholder);
    placeholderToValue.set(placeholder, secret);
    statsByKind.set(kind, (statsByKind.get(kind) ?? 0) + 1);
    return placeholder;
  }

  function maskText(text) {
    assertText(text);
    let masked = text;
    for (const rule of RULES) {
      masked = masked.replace(rule.pattern, (...args) => {
        const groups = args[args.length - 1];
        const secret = groups.secret;
        if (typeof secret !== "string" || secret === "") {
          return args[0];
        }
        return (groups.prefix ?? "") + placeholderFor(secret, rule.kind);
      });
    }
    return masked;
  }

  function maskMessages(messages) {
    if (!Array.isArray(messages)) {
      throw new TypeError("Messages must be an array.");
    }
    return messages.map((message, index) => {
      if (message === null || typeof message !== "object" || Array.isArray(message)) {
        throw new TypeError(`Message at index ${index} must be an object.`);
      }
      const masked = { ...message };
      if (typeof message.content === "string") {
        masked.content = maskText(message.content);
      } else if (Array.isArray(message.content)) {
        masked.content = message.content.map((part) => {
          if (part === null || typeof part !== "object" || Array.isArray(part)) {
            return part;
          }
          if (part.type === "text" && typeof part.text === "string") {
            return { ...part, text: maskText(part.text) };
          }
          return { ...part };
        });
      }
      return masked;
    });
  }

  function unmaskText(text) {
    assertText(text);
    return text.replace(PLACEHOLDER_PATTERN, (placeholder) => {
      return placeholderToValue.get(placeholder) ?? placeholder;
    });
  }

  function unmaskValue(value) {
    if (typeof value === "string") {
      return unmaskText(value);
    }
    if (Array.isArray(value)) {
      return value.map(unmaskValue);
    }
    if (value === null || typeof value !== "object") {
      return value;
    }
    return Object.fromEntries(
      Object.entries(value).map(([key, entry]) => [key, unmaskValue(entry)])
    );
  }

  function stats() {
    return Object.freeze(Object.fromEntries(statsByKind));
  }

  return Object.freeze({
    maskText,
    maskMessages,
    unmaskText,
    unmaskValue,
    stats,
    get size() {
      return valueToPlaceholder.size;
    },
  });
}
