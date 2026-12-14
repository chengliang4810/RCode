interface GitStatusFile {
  path: string;
  index: string;
  working_dir: string;
}
export interface GitStatus { files: GitStatusFile[] }

export interface ProjectEntry {
  id: string;
  path: string;
  /**
   * User-attached directories for a Workspace (0..N, primary first).
   * Omitted on legacy single-path projects (treated as `[path]`).
   * `[]` represents a 0-path blank workspace whose `path` is a Host-managed backing dir.
   */
  paths?: string[];
  label?: string;
  icon?: string | null;
  iconImage?: {
    mime: string;
    updatedAt: number;
    source: 'custom' | 'auto';
  } | null;
  iconBackground?: string | null;
  color?: string | null;
  defaultModel?: string;
  addedAt?: number;
  lastOpenedAt?: number;
  sidebarCollapsed?: boolean;
}
