type TerminalANSIColor = 'black' | 'red' | 'green' | 'yellow' | 'blue' | 'magenta' | 'cyan' | 'white'
  | 'brightBlack' | 'brightRed' | 'brightGreen' | 'brightYellow' | 'brightBlue' | 'brightMagenta' | 'brightCyan' | 'brightWhite';
export type TerminalPalette = { background: string; foreground: string; cursor: string; selectionBackground: string }
  & Partial<Record<TerminalANSIColor | 'cursorAccent' | 'selectionForeground', string>>;
