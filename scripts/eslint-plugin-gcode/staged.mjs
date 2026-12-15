// The index can differ from the files visible in the editor.
export function stagedPaths(git) {
  return git('diff', '--cached', '--name-only', '--diff-filter=ACMR', '-z', '--', 'packages/nsh')
    .split('\0').filter(name => /\.tsx?$/.test(name));
}

export async function lintStaged(eslint, paths, git) {
  const results = [];
  for (const filePath of paths) {
    if (await eslint.isPathIgnored(filePath)) continue;
    results.push(...await eslint.lintText(git('show', ':' + filePath), { filePath }));
  }
  return results;
}
