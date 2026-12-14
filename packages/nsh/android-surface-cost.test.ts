import { readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import ts from 'typescript';
import { expect, test } from 'vitest';

const root = path.dirname(fileURLToPath(import.meta.url));
// Shared iOS materials. Every Android caller replaces them with a solid surface from glass-surface.ts.
const iosMaterials: Record<string, number> = { 'composer-surface.ts': 2, 'projects-presentation.ts': 2 };

function productionSources(directory = root): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap(entry => {
    if (entry.name.startsWith('.') || ['node_modules', 'target', 'tests', 'scripts', 'assets', 'ios', 'android'].includes(entry.name)) return [];
    const file = path.join(directory, entry.name);
    if (entry.isDirectory()) return productionSources(file);
    return /\.tsx?$/.test(entry.name) && !/(?:\.test|-fixture|-test-app|\.d)\.tsx?$/.test(entry.name) ? [path.relative(root, file)] : [];
  });
}

/** Evaluates whether `expr` is statically guaranteed true/false when running on Android. */
function androidTruthiness(expr: ts.Expression, source: ts.SourceFile): boolean | undefined {
  while (ts.isParenthesizedExpression(expr)) expr = expr.expression;
  const condition = expr.getText(source).replace(/\s+|\?(?=\.)/g, '');
  if (/^platform\.desktop(?:(?:===|==)true)?$/.test(condition) || condition === 'hasMacGlass()') return false;
  if (/^platform\.os(?:===|==)['"](?:macos|windows|linux|ios)['"]$/.test(condition)) return false;
  if (/^platform\.os(?:!==|!=)['"](?:macos|windows|linux|ios)['"]$/.test(condition)) return true;
  const alias = ts.isCallExpression(expr) ? expr.expression : expr;
  if (ts.isIdentifier(alias) && ['desktop', 'macDesktop', 'isMacDesktop', 'isDesktop'].includes(alias.text)) {
    for (let owner: ts.Node | undefined = expr.parent; owner; owner = owner.parent) {
      if (!ts.isBlock(owner) && !ts.isSourceFile(owner)) continue;
      for (const statement of owner.statements) {
        if (!ts.isVariableStatement(statement) || !(statement.declarationList.flags & ts.NodeFlags.Const)) continue;
        const binding = statement.declarationList.declarations.find(decl => decl.name.getText(source) === alias.text);
        if (!binding?.initializer || binding.end >= expr.pos) continue;
        if (!ts.isCallExpression(expr)) return androidTruthiness(binding.initializer, source);
        const init = binding.initializer;
        if (ts.isArrowFunction(init) && ts.isExpression(init.body)) return androidTruthiness(init.body, source);
      }
    }
  }
  if (ts.isPrefixUnaryExpression(expr) && expr.operator === ts.SyntaxKind.ExclamationToken) {
    const inner = androidTruthiness(expr.operand, source);
    return inner === undefined ? undefined : !inner;
  }
  if (condition === "variant==='glass'" && source.fileName === 'desktop-theme.ts' &&
      ts.findAncestor(expr, ts.isFunctionDeclaration)?.name?.text === 'desktopIconButtonStyle') return false;
  if (ts.isBinaryExpression(expr)) {
    const op = expr.operatorToken.kind;
    if (op === ts.SyntaxKind.AmpersandAmpersandToken) {
      const left = androidTruthiness(expr.left, source);
      const right = androidTruthiness(expr.right, source);
      if (left === false || right === false) return false;
      if (left === true && right === true) return true;
      return undefined;
    }
    if (op === ts.SyntaxKind.BarBarToken) {
      const left = androidTruthiness(expr.left, source);
      const right = androidTruthiness(expr.right, source);
      if (left === true || right === true) return true;
      if (left === false && right === false) return false;
      return undefined;
    }
    const text = expr.getText(source).replace(/\s+/g, '');
    if (/^(?:platform\.os|os)(?:===|==)['"]android['"]$|^['"]android['"](?:===|==)(?:platform\.os|os)$/i.test(text)) return true;
    if (/^(?:platform\.os|os)(?:!==|!=)['"]android['"]$|^['"]android['"](?:!==|!=)(?:platform\.os|os)$/i.test(text)) return false;
    return undefined;
  }
  if (ts.isIdentifier(expr) && /^(?:is)?android$/i.test(expr.text)) return true;
  return undefined;
}

/** Returns true when `branch` of `conditional` is unreachable on Android. */
function excludesAndroid(conditional: ts.ConditionalExpression, branch: ts.Node, source: ts.SourceFile): boolean {
  const onAndroid = androidTruthiness(conditional.condition, source);
  if (onAndroid === false) return branch === conditional.whenTrue;
  if (onAndroid === true) return branch === conditional.whenFalse;
  return false;
}

const desktopHelpers = new Set([
  'DesktopGoalPanelCard', 'DesktopAboutUpdateSheet', 'desktopPillHover',
  'desktopGlassPillHoverStyle', 'desktopSendButtonHoverStyle', 'desktopGlassToolbarCapsuleStyle',
]);

function outsideAndroid(node: ts.Node, source: ts.SourceFile) {
  for (let child = node, parent = node.parent; parent; child = parent, parent = parent.parent) {
    if (ts.isIfStatement(parent) && child !== parent.expression) {
      const decision = androidTruthiness(parent.expression, source);
      if (decision !== undefined && child === (decision ? parent.elseStatement : parent.thenStatement)) return true;
    }
    if (ts.isJsxElement(parent) && parent.openingElement.tagName.getText(source) === 'If' && child !== parent.openingElement) {
      const when = parent.openingElement.attributes.properties.find(attr => ts.isJsxAttribute(attr) && attr.name.getText(source) === 'when');
      const value = when && ts.isJsxAttribute(when) && when.initializer;
      if (value && ts.isJsxExpression(value) && value.expression && androidTruthiness(value.expression, source) === false) return true;
    }
    if (ts.isFunctionDeclaration(parent) && parent.name && desktopHelpers.has(parent.name.text)) return true;
    if (ts.isVariableDeclaration(parent) && parent.name.getText(source) === 'desktopPillHover') return true;
    if (ts.isConditionalExpression(parent) && child !== parent.condition && excludesAndroid(parent, child, source)) return true;
  }
  return false;
}

const desktopModules = new Set(['desktop-work-status.tsx', 'desktop-tour-stage.tsx', 'desktop-voice.tsx']);
test('desktop surface helpers cannot be mounted by Android callers', () => {
  const reachable: string[] = [];
  for (const file of productionSources()) {
    if (file.startsWith('desktop-')) continue;
    const code = readFileSync(path.join(root, file), 'utf8');
    if (code.includes('desktop-')) {
      for (const entry of ts.preProcessFile(code, true, true).importedFiles) {
        const module = path.basename(entry.fileName).replace(/\.tsx?$/, '') + '.tsx';
        if (desktopModules.has(module)) reachable.push(file + ': ' + module);
      }
    }
    if (![...desktopHelpers, 'desktopIconButtonStyle'].some(name => code.includes(name))) continue;
    const source = ts.createSourceFile(file, code, ts.ScriptTarget.Latest, true);
    const visit = (node: ts.Node) => {
      if (ts.isIdentifier(node) && (desktopHelpers.has(node.text) || node.text === 'desktopIconButtonStyle')) {
        const parent = node.parent;
        if (ts.isImportSpecifier(parent)) {
          if (parent.propertyName && parent.name !== node) reachable.push(file + ': aliased ' + node.text);
          return;
        }
        if ((ts.isFunctionDeclaration(parent) || ts.isVariableDeclaration(parent)) && parent.name === node) return;
        if (node.text === 'desktopIconButtonStyle' && ts.isCallExpression(parent) && parent.arguments[0] &&
          ts.isStringLiteral(parent.arguments[0]) && parent.arguments[0].text !== 'glass') return;
        if (!outsideAndroid(node, source)) reachable.push(file + ': ' + node.text);
      }
      ts.forEachChild(node, visit);
    };
    visit(source);
  }
  expect(reachable).toEqual([]);
});

/** Blur effects that Android would draw: no platform condition around them and no solid surface spread after them. */
function unguardedBlurs(file: string, code: string) {
  if (desktopModules.has(file)) return [];
  const source = ts.createSourceFile(file, code, ts.ScriptTarget.Latest, true, file.endsWith('x') ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const found: string[] = [];
  const hasBlur = (node: ts.Node) => /\b(?:blur|drop-shadow)\(/.test(node.getText(source));
  const guarded = (node: ts.Node) => {
    if (ts.isPropertyAssignment(node) && ts.isObjectLiteralExpression(node.parent)) {
      const later = node.parent.properties.slice(node.parent.properties.indexOf(node) + 1);
      if (later.some(property => ts.isSpreadAssignment(property) && /^android\w+Surface\(/.test(property.expression.getText(source)))) return true;
    }
    return outsideAndroid(node, source);
  };
  const visit = (node: ts.Node) => {
    const style = ts.isPropertyAssignment(node) && ['backdropFilter', 'filter'].includes(node.name.getText(source))
      && hasBlur(node.initializer);
    if (style) {
      // The condition may sit inside the value itself: `filter: platform.os !== 'android' && … ? … : undefined`.
      const value = node.initializer;
      const inline = ts.isConditionalExpression(value)
        && (!hasBlur(value.whenTrue) || excludesAndroid(value, value.whenTrue, source))
        && (!hasBlur(value.whenFalse) || excludesAndroid(value, value.whenFalse, source));
      if (!inline && !guarded(node)) found.push(node.getText(source));
    }
    if ((ts.isStringLiteralLike(node) || ts.isTemplateHead(node) || ts.isTemplateMiddle(node) || ts.isTemplateTail(node))
      && /(?:^|\s)(?:backdrop-blur|blur|drop-shadow)(?:-|\s|$)/.test(node.text)
      && ts.findAncestor(node, ts.isJsxAttribute)?.name.getText(source).toLowerCase().endsWith('class')
      && !guarded(node)) found.push(node.text);
    ts.forEachChild(node, visit);
  };
  visit(source);
  return found;
}

test('no Android surface draws a backdrop blur or a blurred filter shadow', () => {
  const found = Object.fromEntries(productionSources().flatMap(file => {
    const blurs = unguardedBlurs(file, readFileSync(path.join(root, file), 'utf8'));
    return blurs.length && blurs.length !== iosMaterials[file] ? [[file, blurs]] : [];
  }));
  expect(found).toEqual({});
});

/** Tailwind blurred shadow utilities reachable on Android (`shadow`, `shadow-xs`..`2xl`, `shadow-inner`, `shadow-[...]`, `inset-shadow-*`). */
function hasTailwindBlurredShadow(text: string): boolean {
  const tokens = text.trim().split(/\s+/).filter(Boolean);
  if (tokens.includes('android:shadow-none')) return false;
  return tokens.some(token => {
    const parts = token.split(':');
    const variants = parts.slice(0, -1);
    if (variants.some(variant => ['ios', 'web', 'macos', 'windows', 'linux'].includes(variant))) return false;
    const utility = parts.at(-1) ?? '';
    const base = utility.startsWith('shadow-[') || utility.startsWith('inset-shadow-[')
      ? utility
      : utility.split('/')[0] ?? '';
    return /^(?:shadow|shadow-(?:xs|sm|md|lg|xl|2xl|inner)|shadow-\[.+\]|inset-shadow-(?:xs|sm)|inset-shadow-\[.+\])$/.test(base);
  });
}

function templateCancelsAndroidShadow(node: ts.Node): boolean {
  const template = ts.findAncestor(node, ts.isTemplateExpression);
  if (!template) return false;
  const parts = [template.head.text, ...template.templateSpans.map(span => span.literal.text)];
  return parts.some(part => part.trim().split(/\s+/).includes('android:shadow-none'));
}

/** Continuous corners (`Box.drawInCorners` multi-pass layer replay) or blurred `boxShadow` / Tailwind `shadow-*` reachable on Android. */
function unguardedAndroidHeavyDecor(file: string, code: string) {
  if (desktopModules.has(file)) return [];
  const source = ts.createSourceFile(file, code, ts.ScriptTarget.Latest, true, file.endsWith('x') ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const found: string[] = [];
  const classIdentifiers = new Set<string>();
  const collectClassIdentifiers = (node: ts.Node) => {
    if (ts.isJsxAttribute(node) && node.name.getText(source).toLowerCase().endsWith('class') && node.initializer) {
      const scanAttr = (child: ts.Node) => {
        if (ts.isIdentifier(child) && !(ts.isPropertyAccessExpression(child.parent) && child.parent.name === child)) {
          classIdentifiers.add(child.text);
        }
        ts.forEachChild(child, scanAttr);
      };
      scanAttr(node.initializer);
    }
    ts.forEachChild(node, collectClassIdentifiers);
  };
  collectClassIdentifiers(source);

  const inClassContext = (node: ts.Node) => {
    if (ts.findAncestor(node, ts.isJsxAttribute)?.name.getText(source).toLowerCase().endsWith('class')) return true;
    const declaration = ts.findAncestor(node, ts.isVariableDeclaration);
    return !!declaration && ts.isIdentifier(declaration.name) && classIdentifiers.has(declaration.name.text);
  };

  const guarded = (node: ts.Node) => outsideAndroid(node, source);
  const visit = (node: ts.Node) => {
    if (ts.isPropertyAssignment(node)) {
      const name = node.name.getText(source);
      const valueText = node.initializer.getText(source);
      if (name === 'borderCurve' && /continuous/.test(valueText) && !guarded(node)) found.push(node.getText(source));
      if (name === 'boxShadow' && valueText !== 'assistantPanelShadow()' && !guarded(node)) found.push(node.getText(source));
    }
    if ((ts.isStringLiteralLike(node) || ts.isTemplateHead(node) || ts.isTemplateMiddle(node) || ts.isTemplateTail(node))
      && hasTailwindBlurredShadow(node.text)
      && !templateCancelsAndroidShadow(node)
      && inClassContext(node)
      && !guarded(node)) {
      found.push(node.text);
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  return found;
}

test('no Android surface uses continuous corner clipping or blurred boxShadow', () => {
  const iosOnlyHeavyDecor: Record<string, number> = { 'projects-presentation.ts': 2 };
  const found = Object.fromEntries(productionSources().flatMap(file => {
    const heavy = unguardedAndroidHeavyDecor(file, readFileSync(path.join(root, file), 'utf8'));
    return heavy.length && heavy.length !== iosOnlyHeavyDecor[file] ? [[file, heavy]] : [];
  }));
  expect(found).toEqual({});
});

test('the scan reports blurs without an Android branch and accepts guarded ones', () => {
  const scan = (code: string) => unguardedBlurs('sample.tsx', code).length;
  expect(scan("if (platform.os === 'macos') { const a = { filter: 'blur(1px)' }; }")).toBe(0);
  expect(scan("if (platform.desktop) {} else { const a = { filter: 'blur(1px)' }; }")).toBe(1);
  expect(scan("const desktop = falseOrTrue; if (desktop) { const a = { filter: 'blur(1px)' }; }")).toBe(1);
  expect(scan("const desktop = platform?.desktop === true; if (desktop) { const a = { filter: 'blur(1px)' }; }")).toBe(0);
  expect(scan("const a = <If when={platform.desktop}><View class='blur-md' /></If>")).toBe(0);
  expect(scan("const a = <If when={platform.desktop} else={<View class='blur-md' />} />")).toBe(1);
  expect(scan(`const a = <View style={{ backdropFilter: 'blur(20px)' }} />`)).toBe(1);
  expect(scan('const a = { filter: dark ? `drop-shadow(0 1px 1px ${c})` : undefined }')).toBe(1);
  expect(scan(`const a = <View class="backdrop-blur-md" />`)).toBe(1);
  expect(scan(`const a = { ...androidFloatingSurface(), backdropFilter: 'blur(20px)' }`)).toBe(1);
  expect(scan(`const a = { backdropFilter: 'blur(20px)', ...androidFloatingSurface() }`)).toBe(0);
  expect(scan(`const a = android ? solid() : { backdropFilter: 'blur(20px)' }`)).toBe(0);
  expect(scan(`const a = { filter: platform.os !== 'android' && dark ? 'drop-shadow(0 1px 1px #000)' : undefined }`)).toBe(0);
  expect(scan(`const a = { filter: platform.os === 'android' ? 'blur(20px)' : undefined }`)).toBe(1);
  expect(scan(`const a = android ? { backdropFilter: 'blur(20px)' } : solid()`)).toBe(1);
  expect(scan(`const a = { filter: platform.os !== 'android' ? undefined : 'drop-shadow(0 1px 1px #000)' }`)).toBe(1);
  expect(scan(`const a = { filter: platform.os !== 'android' || enabled ? 'blur(20px)' : undefined }`)).toBe(1);
  expect(scan(`const a = { filter: platform.os === 'android' && enabled ? undefined : 'blur(20px)' }`)).toBe(1);
  expect(scan(`const a = { filter: !android && dark ? 'drop-shadow(0 1px 1px #000)' : undefined }`)).toBe(0);
});

test('the scan reports unguarded Tailwind shadow classes and accepts guarded or non-blur ones', () => {
  const scan = (code: string) => unguardedAndroidHeavyDecor('sample.tsx', code).length;
  expect(scan(`const a = <View class="rounded-xl bg-card shadow-sm" />`)).toBe(1);
  expect(scan(`const a = <View popupClass="rounded-xl shadow-md" />`)).toBe(1);
  expect(scan(`const a = <View class="rounded-xl shadow-lg" />`)).toBe(1);
  expect(scan(`const a = <View class="rounded-xl shadow-xl" />`)).toBe(1);
  expect(scan(`const a = <View class="rounded-xl shadow-2xl" />`)).toBe(1);
  expect(scan(`const a = <View class="rounded-xl shadow-[0_4px_12px_rgba(0,0,0,0.2)]" />`)).toBe(1);
  expect(scan(`const a = <View class="rounded-xl shadow" />`)).toBe(1);
  expect(scan(`const card = 'rounded-xl shadow-sm'; const a = <View class={\`\${card} p-3\`} />`)).toBe(1);
  expect(scan(`const a = <View class="rounded-xl shadow-none" />`)).toBe(0);
  expect(scan(`const a = <View class="rounded-xl ios:shadow-sm" />`)).toBe(0);
  expect(scan(`const a = <View class="rounded-xl shadow-sm android:shadow-none" />`)).toBe(0);
  expect(scan(`const a = <View popupClass={platform.os === 'android' ? 'rounded-2xl' : 'rounded-xl shadow-md'} />`)).toBe(0);
  expect(scan(`const card = () => platform.os === 'android' ? 'rounded-xl' : 'rounded-xl shadow-sm'; const a = <View class={\`\${card()} p-3\`} />`)).toBe(0);
  expect(scan(`const a = <View class="rounded-xl drop-shadow-md" />`)).toBe(0);
  expect(scan(`const a = <View class="rounded-xl focus-visible:ring-2 focus-visible:ring-ring" />`)).toBe(0);
});

function mountsAndroidShader(code: string) {
  const source = ts.createSourceFile('surface.tsx', code, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const mounts: (ts.JsxOpeningElement | ts.JsxSelfClosingElement)[] = [];
  function visit(node: ts.Node) {
    if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) mounts.push(node);
    ts.forEachChild(node, visit);
  }
  visit(source);
  function guarded(node: ts.Node) {
    if (outsideAndroid(node, source)) return true;
    for (let child = node; child.parent; child = child.parent) {
      if (!ts.isBlock(child.parent)) continue;
      for (const stmt of child.parent.statements) {
        if (stmt.end > child.pos) break;
        if (!ts.isIfStatement(stmt) || androidTruthiness(stmt.expression, source) !== true) continue;
        const branch = stmt.thenStatement;
        if (ts.isReturnStatement(branch) || (ts.isBlock(branch) && branch.statements.some(ts.isReturnStatement))) return true;
      }
    }
    return false;
  }
  return mounts.some(node => {
    if (!['Shader', 'ShaderEffect'].includes(node.tagName.getText(source)) || guarded(node)) return false;
    const owner = ts.findAncestor(node, ts.isFunctionDeclaration);
    if (!owner?.name || owner.modifiers?.some(m => m.kind === ts.SyntaxKind.ExportKeyword)) return true;
    const calls = mounts.filter(m => m.tagName.getText(source) === owner.name!.text);
    return !calls.length || calls.some(call => !guarded(call));
  });
}

test('shader fallback must return before every Android mount, including local wrappers', () => {
  const wrapper = 'function Fx() { return <ShaderEffect />; }';
  const app = (branch: string) => wrapper + 'export function App() {' + branch + ' return <Fx />; }';
  expect(mountsAndroidShader(app("if (platform.os === 'android' || platform.desktop) { return <View />; }"))).toBe(false);
  expect(mountsAndroidShader(app("if (platform.os === 'android' && ready) return <View />;"))).toBe(true);
  expect(mountsAndroidShader(app("if (platform.os === 'android') return <Fx />;"))).toBe(true);
  expect(mountsAndroidShader(app("if (platform.os === 'android') return <View />;") + 'const bad = <Fx />;')).toBe(true);
});

test('no Android home or chat surface mounts a live Shader without an Android fallback', () => {
  // Welcome art only renders on the unpaired onboarding screen, never in connected Home/Chat hot paths.
  const onboardingOnly = new Set(['mobile-welcome-art.tsx']);
  const unguarded = productionSources().filter(file => {
    if (onboardingOnly.has(file)) return false;
    const code = readFileSync(path.join(root, file), 'utf8');
    if (!/<Shader(?:Effect)?\b/.test(code)) return false;
    return mountsAndroidShader(code);
  });
  expect(unguarded).toEqual([]);
});
