import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import test from "node:test";
import { demoPath, demos, featureDemo, languages, pickStrings, themes } from "../lib/feature-demos.mjs";

const palette = JSON.parse(readFileSync("resources/theme.json", "utf8"));
const strings = (locale) => pickStrings((file) => JSON.parse(readFileSync(`locales/${locale}/${file}.json`, "utf8")));
// Text widths without a browser: wide enough that long labels must be cut.
const measure = (text, font) => [...text].length * Number(/(\d+(?:\.\d+)?)px/.exec(font)[1]) * 0.62;

test("every demo draws in every README language from the locale strings, within GitHub's SVG policy", () => {
  for (const { lang, locale } of languages) {
    const s = strings(locale);
    for (const id of demos)
      for (const theme of themes) {
        const svg = featureDemo({ id, lang, theme, palette, strings: s, measure });
        const where = `${id} ${lang} ${theme}`;
        assert.ok(svg.startsWith('<svg xmlns="http://www.w3.org/2000/svg"'), where);
        assert.doesNotMatch(svg, /<script|<foreignObject|javascript:|<image|filter=/i, where);
        for (const [, value] of svg.matchAll(/url\(([^)]*)\)/g)) assert.match(value, /^#/, where);
        // No unfilled placeholder, missing value or broken number in the text.
        assert.doesNotMatch(svg, />[^<]*\{\w+\}[^<]*</, where);
        assert.doesNotMatch(svg, /undefined|NaN/, where);
        assert.match(svg, /@media \(prefers-reduced-motion:reduce\)/, where);
        // Figures follow the region's decimal mark.
        if (["de", "es", "fr", "ru"].includes(lang) && id === "performance") assert.match(svg, />41%  3,94 GHz</, where);
      }
  }
});

test("each README shows the pure black theme screenshots and feature demos of its own language, and the files exist", () => {
  const files = { "zh-CN": "README.md", "zh-TW": "README.zh-TW.md", en: "README.en.md", es: "README.es.md", de: "README.de.md", ja: "README.ja.md", ko: "README.ko.md", fr: "README.fr.md", ru: "README.ru.md" };
  const groups = {
    "zh-CN": {
      hero: "docs/images/screenshot-black.png",
      assets: ["governor-zh-CN.png", "dpc-zh-CN.gif", "vram-zh-CN.gif", "memory-zh-CN.gif", "memory-timing-zh-CN.png", "processes-zh-CN.gif"],
    },
    en: {
      hero: "docs/images/screenshot-en-black.png",
      assets: ["governor-en.png", "dpc-en.gif", "vram-en.gif", "memory-en.gif", "memory-timing-en.png", "processes-en.gif"],
    },
  };
  for (const { lang } of languages) {
    const text = readFileSync(files[lang], "utf8");
    const group = groups[lang === "zh-TW" ? "zh-CN" : lang] ?? groups.en;
    assert.ok(text.includes(group.hero), `${files[lang]} lacks ${group.hero}`);
    assert.ok(existsSync(group.hero), `${group.hero} is missing`);
    assert.doesNotMatch(text, /screenshot-(?:dark|light)\.png/, `${files[lang]} still uses the old hero screenshots`);
    for (const asset of group.assets) {
      const path = `docs/images/features/${asset}`;
      assert.ok(text.includes(path), `${files[lang]} lacks ${path}`);
      assert.ok(existsSync(path), `${path} is missing`);
    }
  }
});
