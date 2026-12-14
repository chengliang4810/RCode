export const scriptMethods = [
  { name: 'gcode.sessions.create', signature: 'create({ project, prompt, model, wait })', description: '在指定项目新建会话并执行提示词' },
  { name: 'gcode.models.match', signature: 'match(query)', description: '匹配已配置的模型' },
  { name: 'gcode.projects.list', signature: 'list()', description: '获取本机项目列表' },
];
