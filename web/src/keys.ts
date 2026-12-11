// Maps KeyboardEvent.code to the names .NET's System.Windows.Forms.Keys understands.
const SPECIAL: Record<string, string> = {
  Space: 'Space', Enter: 'Enter', NumpadEnter: 'Enter', Tab: 'Tab', Escape: 'Escape', Backspace: 'Back',
  Delete: 'Delete', Insert: 'Insert', Home: 'Home', End: 'End', PageUp: 'PageUp', PageDown: 'PageDown',
  ArrowLeft: 'Left', ArrowRight: 'Right', ArrowUp: 'Up', ArrowDown: 'Down',
  Minus: 'OemMinus', Equal: 'Oemplus', Comma: 'Oemcomma', Period: 'OemPeriod', Slash: 'OemQuestion',
  Backquote: 'Oemtilde', BracketLeft: 'OemOpenBrackets', BracketRight: 'OemCloseBrackets',
  Backslash: 'OemPipe', Semicolon: 'OemSemicolon', Quote: 'OemQuotes', IntlBackslash: 'OemBackslash',
  PrintScreen: 'PrintScreen', Pause: 'Pause', ScrollLock: 'Scroll', CapsLock: 'CapsLock', ContextMenu: 'Apps',
  NumpadAdd: 'Add', NumpadSubtract: 'Subtract', NumpadMultiply: 'Multiply', NumpadDivide: 'Divide', NumpadDecimal: 'Decimal',
};

const PRETTY: Record<string, string> = {
  Back: 'Backspace', OemMinus: '-', Oemplus: '=', Oemcomma: ',', OemPeriod: '.', OemQuestion: '/', Oemtilde: '`',
  OemOpenBrackets: '[', OemCloseBrackets: ']', OemPipe: '\\', OemSemicolon: ';', OemQuotes: "'", OemBackslash: '\\',
  Left: '←', Right: '→', Up: '↑', Down: '↓', Add: 'Num +', Subtract: 'Num −', Multiply: 'Num *', Divide: 'Num /', Decimal: 'Num .',
};

const MODIFIER_CODES = new Set([
  'ControlLeft', 'ControlRight', 'ShiftLeft', 'ShiftRight', 'AltLeft', 'AltRight', 'MetaLeft', 'MetaRight',
]);

/** Returns "Ctrl+Shift+F5" style text, or null while only modifiers are held. */
export function comboFromEvent(e: {code: string; ctrlKey: boolean; altKey: boolean; shiftKey: boolean; metaKey: boolean}): string | null {
  if (MODIFIER_CODES.has(e.code)) return null;
  let key: string | undefined;
  if (/^Key[A-Z]$/.test(e.code)) key = e.code.slice(3);
  else if (/^Digit[0-9]$/.test(e.code)) key = 'D' + e.code.slice(5);
  else if (/^Numpad[0-9]$/.test(e.code)) key = 'NumPad' + e.code.slice(6);
  else if (/^F([1-9]|1[0-9]|2[0-4])$/.test(e.code)) key = e.code;
  else key = SPECIAL[e.code];
  if (!key) return null;
  const parts: string[] = [];
  if (e.ctrlKey) parts.push('Ctrl');
  if (e.altKey) parts.push('Alt');
  if (e.shiftKey) parts.push('Shift');
  if (e.metaKey) parts.push('Win');
  parts.push(key);
  return parts.join('+');
}

/** "Ctrl+D1" -> "Ctrl + 1" for display. */
export function prettyCombo(combo: string): string {
  return combo
    .split('+')
    .map(p => PRETTY[p] ?? (/^D[0-9]$/.test(p) ? p.slice(1) : p.replace(/^NumPad/, 'Num ')))
    .join(' + ');
}
