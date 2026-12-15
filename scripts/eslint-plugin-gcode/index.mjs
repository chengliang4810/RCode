import { createHash } from 'node:crypto';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import parser from '@typescript-eslint/parser';

const root = fileURLToPath(new URL('../../', import.meta.url));
const tag = node => node.name?.name ?? node.openingElement?.name?.name;
const attr = (node, name) => node.attributes.find(a => a.name?.name === name);
const literal = node => node?.type === 'JSXExpressionContainer' ? literal(node.expression)
  : node?.type === 'Literal' ? node.value
  : node?.type === 'TemplateLiteral' && !node.expressions.length ? node.quasis[0].value.cooked : undefined;
const value = (node, name) => literal(attr(node, name)?.value);
const children = node => node.parent.children?.filter(c => c.type !== 'JSXText' || c.value.trim()) ?? [];
const directIcon = node => tag(node) === 'Button' && children(node).length === 1 && tag(children(node)[0]) === 'Icon';
const interactive = node => tag(node) === 'Button' || !!attr(node, 'onPress');
const isSettings = file => /(?:^|\/)(?:desktop-)?settings[-./]/.test(file);
const colorKey = /^(?:color|background|fill|stroke|.*Color)$/;
const color = /^(?:#(?:[\da-f]{3,4}|[\da-f]{6}|[\da-f]{8})|(?:rgba?|hsla?)\(.+\)|white|black|red|green|blue)$/i;
const palette = /(?:^|[\s:])(?:bg|text|border|ring|fill|stroke)-(?:white|black|(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)-\d{2,3}|\[#(?:[\da-f]{3,8})\])(?=$|[\s/])/i;
const uiText = text => typeof text === 'string' && /[\p{L}]/u.test(text) && !/^(?:https?:\/\/|data:|\/)/.test(text);
const symbol = /^(?:[+＋×✕✖✗✓✔☰⋮⋯⚙←↑→↓↻↺⌫‹›«»]|[\p{Extended_Pictographic}\uFE0F\u200D]+)$/u;
const controls = new Set(['Input', 'Editor', 'SettingsTextInput', 'SettingsInputRow', 'SettingsCodeEditor']);
const foreignIcons = /^(?:@remixicon\/|@tabler\/icons|@fortawesome\/|@phosphor-icons\/|@heroicons\/|react-icons(?:\/|$)|lucide(?:[-/]|$)|@mui\/icons-material|@expo\/vector-icons)/;

function strings(node, visit) {
  if (!node) return;
  if (node.type === 'JSXExpressionContainer') return strings(node.expression, visit);
  if (node.type === 'ConditionalExpression') {
    strings(node.consequent, visit);
    strings(node.alternate, visit);
  } else if (node.type === 'LogicalExpression') strings(node.right, visit);
  else if (typeof literal(node) === 'string') visit(node, literal(node));
}

const checks = {
  'require-shared-controls': ['设置页请复用 SettingsTextInput、SettingsSelect 或 SettingsToggleRow。', (report, file) => ({
    JSXOpeningElement(node) {
      if (isSettings(file) && !file.endsWith('/settings-controls.tsx') && ['Input', 'Select', 'Switch'].includes(tag(node))) report(node);
    },
  })],
  'no-legacy-components': ['NSH 页面禁止引用旧 Web UI 控件，请使用原生共享控件。', report => ({
    ImportDeclaration(node) {
      if (/(?:^@\/components\/ui\/|^@jimuqu\/ui(?:\/|$)|\/packages\/ui\/src\/components\/ui\/)/.test(node.source.value)) report(node.source);
    },
  })],
  'no-foreign-icons': ['操作图标请使用共享 Icon 和 Lucide 图标集。', report => ({
    ImportDeclaration(node) {
      if (foreignIcons.test(node.source.value)) report(node.source);
    },
    ImportExpression(node) {
      if (foreignIcons.test(literal(node.source))) report(node.source);
    },
    CallExpression(node) {
      if (node.callee.name === 'require' && foreignIcons.test(literal(node.arguments[0]))) report(node);
    },
  })],
  'no-raw-svg-icons': ['操作控件中的 SVG 请改用共享 Icon。', report => ({
    JSXOpeningElement(node) {
      if (!['svg', 'Svg'].includes(tag(node))) return;
      for (let p = node.parent.parent; p; p = p.parent) {
        if (p.type === 'JSXElement' && interactive(p.openingElement)) return report(node);
      }
    },
  })],
  'no-text-icons': ['请使用共享 Icon 代替字符或 Emoji 操作图标。', report => ({
    JSXOpeningElement(node) {
      if (!interactive(node)) return;
      for (const child of children(node)) {
        const content = tag(child) === 'Text' ? child.children : [child];
        if (content.length !== 1) continue;
        const text = content[0].type === 'JSXText' ? content[0].value : literal(content[0]);
        if (typeof text === 'string' && symbol.test(text.trim())) report(content[0]);
      }
    },
  })],
  'no-hardcoded-colors': ['请使用主题颜色 token 或语义类名。', (report, file) => {
    // This module defines the palette itself, not a consuming surface.
    if (file === 'packages/nsh/desktop-theme.ts') return {};
    const check = (node, text) => { if (color.test(text.trim())) report(node); };
    return {
      Property(node) {
        if (colorKey.test(node.key.name ?? literal(node.key))) strings(node.value, check);
      },
      JSXAttribute(node) {
        if (colorKey.test(tag(node))) strings(node.value, check);
        if (['class', 'className'].includes(tag(node))) strings(node.value, (n, text) => {
          if (palette.test(text)) report(n);
        });
      },
    };
  }],
  'no-arbitrary-font-size': ['请使用项目的排版样式，避免任意字号类。', report => ({
    JSXAttribute(node) {
      if (['class', 'className'].includes(tag(node))) strings(node.value, (n, text) => {
        if (/\btext-\[\d+(?:\.\d+)?(?:px|pt|rem|em)\]/.test(text)) report(n);
      });
    },
  })],
  'require-shared-button': ['请用 nsh/base 的 Button 或共享操作组件。', report => ({
    JSXOpeningElement(node) {
      if (tag(node) === 'button' || (tag(node) === 'View' && value(node, 'role') === 'button' && attr(node, 'onPress')
          && !attr(node, 'onDragStart') && !attr(node, 'onLongPress'))) report(node);
    },
    ImportDeclaration(node) {
      if (!/^(?:react-native|@mui\/material|antd|@chakra-ui\/react)$/.test(node.source.value)) return;
      for (const spec of node.specifiers) if (spec.imported?.name === 'Button') report(spec);
    },
  })],
  'require-accessible-label': ['纯图标按钮需提供本地化的 accessibilityLabel。', report => ({
    JSXOpeningElement(node) {
      if (directIcon(node) && !attr(node, 'accessibilityLabel') && !attr(node, 'accessibilityLabelledBy')
          && !node.attributes.some(a => a.type === 'JSXSpreadAttribute')) report(node);
    },
  })],
  'require-tooltip': ['桌面纯图标按钮需提供可发现的 tooltip。', (report, file) => ({
    JSXOpeningElement(node) {
      if (!/\/desktop-/.test(file) || !directIcon(node) || attr(node, 'tooltip')
          || node.attributes.some(a => a.type === 'JSXSpreadAttribute')) return;
      if (/Tooltip/.test(tag(node.parent.parent))) return;
      report(node);
    },
  })],
  'no-hardcoded-text': ['请从国际化字典读取界面文案。', report => ({
    JSXText(node) {
      if (['Text', 'Button'].includes(tag(node.parent)) && uiText(node.value.trim())) report(node);
    },
    JSXAttribute(node) {
      if (['label', 'accessibilityLabel', 'placeholder', 'tooltip'].includes(tag(node)) && uiText(literal(node.value))) report(node.value);
    },
    JSXExpressionContainer(node) {
      if (tag(node.parent) === 'Text' && uiText(literal(node))) report(node);
    },
  })],
  'prefer-autosave': ['普通设置应自动保存。创建、发布等确认操作应使用具体动作。', (report, file) => ({
    JSXOpeningElement(node) {
      if (!isSettings(file) || !['SettingsConfirmButton', 'SettingsActionButton', 'Button'].includes(tag(node))) return;
      const label = attr(node, 'label')?.value?.expression;
      if (/^(?:sidebarFilesTree\.menu\.save|settings\.common\.actions\.saveChanges)$/.test(literal(label?.arguments?.[0]))
          || /^(?:Save|保存)$/.test(value(node, 'label'))) report(node);
    },
  })],
  'save-on-blur': ['输入期间只更新草稿，写入应移到 onBlur。', report => ({
    JSXOpeningElement(node) {
      if (!controls.has(tag(node))) return;
      const handler = attr(node, 'onChange')?.value?.expression;
      const body = handler?.body;
      const expr = body?.type === 'BlockStatement' ? body.body.map(s => s.expression ?? s.argument) : [body ?? handler];
      for (let item of expr) {
        while (item?.type === 'UnaryExpression' || item?.type === 'AwaitExpression') item = item.argument;
        const target = item?.callee ?? item;
        if (/^(?:save|persist|writeSettings|saveSettings|saveChanges|autoSave|savePatch)$/.test(target?.name ?? target?.property?.name)) report(item);
      }
    },
  })],
  'no-drag-handle': ['排序使用整行拖拽，不添加专用拖拽手柄。', report => ({
    JSXOpeningElement(node) {
      if (['DragHandle', 'SortHandle'].includes(tag(node)) || /(?:^|-)drag-handle(?:-|$)/.test(value(node, 'testID'))
          || (tag(node) === 'Icon' && /^(?:grip-vertical|drag-handle|draggable)$/.test(value(node, 'name')))) report(node);
    },
  })],
  'no-inline-feedback': ['临时保存或复制提示使用 Toast，避免推挤相邻控件。', report => ({
    JSXOpeningElement(node) {
      if (tag(node) !== 'If') return;
      const when = attr(node, 'when')?.value?.expression;
      const name = when?.callee ?? when;
      if (/^(?:justSaved|justCopied|showSaved|showCopied)$/.test(name?.name ?? name?.property?.name)
          && children(node).some(child => tag(child) === 'Text')) report(node);
    },
  })],
  'no-direct-fetch': ['界面请求使用所属运行时的请求模块。', report => ({
    CallExpression(node) {
      const callee = node.callee;
      if (callee.name === 'fetch' || (['window', 'globalThis'].includes(callee.object?.name) && callee.property?.name === 'fetch')) report(callee);
    },
  })],
  'no-hardcoded-endpoint': ['请求地址由运行时提供，避免写死服务地址。', report => ({
    CallExpression(node) {
      if (!['fetch', 'runtimeFetch', 'request', 'transaction'].includes(node.callee.name ?? node.callee.property?.name)) return;
      const arg = node.arguments[0];
      if (/^(?:https?|wss?):\/\//i.test(literal(arg) ?? arg?.quasis?.[0]?.value?.raw)) report(arg);
    },
  })],
  'numeric-icon-size': ['Icon 的 size 应使用数值。', report => ({
    JSXOpeningElement(node) {
      if (tag(node) !== 'Icon') return;
      const size = attr(node, 'size')?.value;
      if (size?.type === 'Literal' && /^[1-9]\d{0,2}$/.test(size.value)) {
        report(size, fixer => fixer.replaceText(size, '{' + size.value + '}'));
      }
    },
  })],
};

export const ruleNames = Object.keys(checks);

// Scope existing findings to their module, owning declaration, rule and syntax.
// Identical occurrences are counted, so copying a grandfathered violation fails.
function fingerprint(source, node, entries) {
  let anchor, owner = '';
  for (let p = node; p; p = p.parent) {
    if (p.type === 'JSXOpeningElement' || p.type === 'Property' || p.type === 'JSXAttribute') {
      anchor ??= p;
    }
    if (p.type === 'FunctionDeclaration' || p.type === 'VariableDeclarator') {
      owner = p.id?.name ?? '';
      break;
    }
  }
  const text = source.getText(anchor ?? node).replaceAll('\r\n', '\n');
  const digest = value => createHash('sha256').update(owner + '\n' + value).digest('hex').slice(0, 20);
  const hash = digest(text);
  if (!entries || entries[hash] || !text.includes('\n')) return hash;
  // Keep counts and pruning on the original key for baselines captured with CRLF.
  const crlf = digest(text.replaceAll('\n', '\r\n'));
  return entries[crlf] ? crlf : hash;
}

export const uiFiles = ['packages/nsh/**/*.tsx', 'packages/nsh/**/*-{style,styles,theme,palette,colors}.ts'];

export function uiConfig({ baseline = {}, inventory } = {}) {
  const rules = Object.fromEntries(Object.entries(checks).map(([name, [message, listen]]) => [name, {
    meta: { type: 'problem', schema: [], messages: { violation: message }, ...(name === 'numeric-icon-size' && { fixable: 'code' }) },
    create(context) {
      const file = path.relative(root, context.filename).replaceAll('\\', '/');
      const key = file + ':' + name;
      const seen = new Map();
      return listen((node, fix) => {
        const hash = fingerprint(context.sourceCode, node, baseline[key]);
        const count = (seen.get(hash) ?? 0) + 1;
        seen.set(hash, count);
        if (inventory) (inventory[key] ??= {})[hash] = count;
        if (count > (baseline[key]?.[hash] ?? 0)) context.report({ node, messageId: 'violation', fix });
      }, file);
    },
  }]));
  return [{
    files: uiFiles,
    ignores: ['**/node_modules/**', '**/.nsh/**', '**/target/**', '**/dist/**', '**/tests/**', '**/__tests__/**',
      '**/*.test.tsx', '**/*-fixture.tsx', '**/*.fixture.tsx', '**/*-test-app.tsx', '**/mockups/**',
      'packages/nsh/features-write-ui-app.tsx'],
    languageOptions: { parser, parserOptions: { ecmaFeatures: { jsx: true } } },
    linterOptions: { noInlineConfig: true },
    plugins: { gcode: { rules } },
    rules: Object.fromEntries(ruleNames.map(name => ['gcode/' + name, 'error'])),
  }];
}
