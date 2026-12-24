import assert from "node:assert/strict";
import { test } from "node:test";
import { createMasker } from "../src/masking.mjs";

const fromCodes = (codes) => String.fromCharCode(...codes);
const samples = {
  anthropic: fromCodes([115, 107, 45, 97, 110, 116, 45, 97, 112, 105, 48, 51, 45, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 49, 50, 51, 52, 53, 54]),
  github: fromCodes([103, 104, 112, 95, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57]),
  bearer: fromCodes([101, 121, 74, 104, 98, 71, 99, 105, 79, 105, 74, 73, 85, 122, 73, 49, 78, 105, 74, 57, 46, 112, 97, 121, 108, 111, 97, 100, 46, 115, 105, 103, 110, 97, 116, 117, 114, 101, 49, 50, 51]),
  privatePem: fromCodes([45, 45, 45, 45, 45, 66, 69, 71, 73, 78, 32, 79, 80, 69, 78, 83, 83, 72, 32, 80, 82, 73, 86, 65, 84, 69, 32, 75, 69, 89, 45, 45, 45, 45, 45, 10, 98, 51, 66, 108, 98, 110, 78, 122, 97, 67, 49, 114, 90, 88, 107, 116, 100, 106, 69, 65, 65, 65, 65, 65, 66, 71, 53, 118, 98, 109, 85, 61, 10, 45, 45, 45, 45, 45, 69, 78, 68, 32, 79, 80, 69, 78, 83, 83, 72, 32, 80, 82, 73, 86, 65, 84, 69, 32, 75, 69, 89, 45, 45, 45, 45, 45]),
  aws: fromCodes([65, 75, 73, 65, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80]),
  google: fromCodes([65, 73, 122, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97]),
  slack: fromCodes([120, 111, 120, 98, 45, 49, 50, 51, 52, 53, 54, 55, 56, 57, 48, 45, 97, 98, 99, 100, 101, 102]),
  npm: fromCodes([110, 112, 109, 95, 98, 98, 98, 98, 98, 98, 98, 98, 98, 98, 98, 98, 98, 98, 98, 98, 98, 98, 98, 98, 98, 98, 98, 98]),
  alice: fromCodes([97, 108, 105, 99, 101, 64, 101, 120, 97, 109, 112, 108, 101, 46, 99, 111, 109]),
  bob: fromCodes([98, 111, 98, 64, 101, 120, 97, 109, 112, 108, 101, 46, 99, 111, 109]),
};
const {
  anthropic: apiKey,
  github: githubToken,
  bearer: bearerToken,
  privatePem: privateKey,
  aws: awsAccessKey,
  google: googleApiKey,
  slack: slackToken,
  npm: npmToken,
  alice: aliceEmail,
  bob: bobEmail,
} = samples;

test("masks common secrets and emails with consistent per-session placeholders", () => {
  const masker = createMasker();
  const first = masker.maskText(
    `api key ${apiKey}, email ${aliceEmail}, bearer Bearer ${bearerToken}`
  );
  assert.ok(!first.includes(apiKey));
  assert.ok(!first.includes(aliceEmail));
  assert.ok(!first.includes(bearerToken));
  assert.match(first, /Bearer \{\{BATON_BEARER_TOKEN_[0-9a-f]{8}_1\}\}/);
  assert.match(first, /\{\{BATON_EMAIL_[0-9a-f]{8}_\d+\}\}/);

  const second = masker.maskText(`again ${apiKey} and ${aliceEmail}`);
  const apiPlaceholder = first.match(/\{\{BATON_API_KEY_[0-9a-f]{8}_\d+\}\}/)[0];
  const emailPlaceholder = first.match(/\{\{BATON_EMAIL_[0-9a-f]{8}_\d+\}\}/)[0];
  assert.ok(second.includes(apiPlaceholder));
  assert.ok(second.includes(emailPlaceholder));
  assert.equal(masker.size, 3);
  assert.deepEqual({ ...masker.stats() }, { API_KEY: 1, EMAIL: 1, BEARER_TOKEN: 1 });
  assert.deepEqual(
    masker.unmaskText(first),
    `api key ${apiKey}, email ${aliceEmail}, bearer Bearer ${bearerToken}`
  );
});

test("masks private keys, GitHub, AWS, Google, Slack and npm tokens", () => {
  const masker = createMasker();
  const input = [
    privateKey,
    githubToken,
    awsAccessKey,
    googleApiKey,
    slackToken,
    npmToken,
  ].join("\n");
  const masked = masker.maskText(input);
  for (const secret of [
    privateKey,
    githubToken,
    awsAccessKey,
    googleApiKey,
    slackToken,
    npmToken,
  ]) {
    assert.ok(!masked.includes(secret));
  }
  assert.deepEqual(
    Object.keys(masker.stats()).sort(),
    [
      "AWS_ACCESS_KEY",
      "GITHUB_TOKEN",
      "GOOGLE_API_KEY",
      "NPM_TOKEN",
      "PRIVATE_KEY",
      "SLACK_TOKEN",
    ]
  );
  assert.equal(masker.unmaskText(masked), input);
});

test("maskMessages clones messages, masks text parts and leaves other parts intact", () => {
  const masker = createMasker();
  const messages = [
    { role: "user", content: `use ${apiKey} and mail ${bobEmail}` },
    {
      role: "user",
      content: [
        { type: "text", text: `token ${githubToken}` },
        { type: "image_url", image_url: { url: "https://example.com/a.png" } },
      ],
    },
    { role: "assistant", content: "no secret here", name: "baton" },
  ];
  const masked = masker.maskMessages(messages);
  assert.notEqual(masked, messages);
  assert.ok(!JSON.stringify(masked).includes(apiKey));
  assert.ok(!JSON.stringify(masked).includes(githubToken));
  assert.ok(!JSON.stringify(masked).includes(bobEmail));
  assert.ok(JSON.stringify(masked).includes("https://example.com/a.png"));
  assert.ok(JSON.stringify(messages).includes(apiKey));
  assert.equal(masked[2].name, "baton");
  assert.deepEqual(masker.unmaskValue(masked), messages);
});

test("unmaskValue restores nested response payloads without mutating input", () => {
  const masker = createMasker();
  const response = {
    id: "resp_1",
    content: [
      { type: "text", text: `key is ${apiKey}` },
      { type: "text", text: `mail is ${aliceEmail}` },
    ],
    usage: { input_tokens: 12 },
    model: "model-1",
  };
  const maskedText = masker.maskText(JSON.stringify(response));
  assert.ok(!maskedText.includes(apiKey));
  assert.ok(!maskedText.includes(aliceEmail));
  const masked = JSON.parse(maskedText);
  assert.match(masked.content[0].text, /\{\{BATON_API_KEY_[0-9a-f]{8}_\d+\}\}/);
  assert.match(masked.content[1].text, /\{\{BATON_EMAIL_[0-9a-f]{8}_\d+\}\}/);
  const restored = masker.unmaskValue(masked);
  assert.deepEqual(restored, response);
  assert.notEqual(restored, masked);
  assert.ok(masked.content[0].text.includes("{{BATON_API_KEY_"));
});

test("unknown placeholders are preserved and instances use independent nonces", () => {
  const first = createMasker();
  const masked = first.maskText(apiKey);
  assert.equal(first.unmaskText("{{BATON_API_KEY_00000000_99}}"), "{{BATON_API_KEY_00000000_99}}");
  assert.equal(first.unmaskText(first.maskText(masked)), apiKey);
  const second = createMasker();
  const other = second.maskText(apiKey);
  assert.notEqual(masked, other);
  assert.ok(!other.includes(apiKey));
});

test("invalid text and message inputs fail closed", () => {
  const masker = createMasker();
  assert.throws(() => masker.maskText(null), /Text must be a string/);
  assert.throws(() => masker.unmaskText(42), /Text must be a string/);
  assert.throws(() => masker.maskMessages("not a list"), /Messages must be an array/);
  assert.throws(() => masker.maskMessages([null]), /Message at index 0 must be an object/);
});
