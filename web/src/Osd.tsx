import {useEffect, useState} from 'react';
import {HStack} from '@astryxdesign/core/Layout';
import {Text} from '@astryxdesign/core/Text';
import {listen} from '@tauri-apps/api/event';

/** The DPI badge window: one line of text, updated by the "osd" event. */
export default function Osd() {
  const [text, setText] = useState('');
  useEffect(() => {
    const off = listen<string>('osd', e => setText(e.payload));
    return () => {
      off.then(f => f());
    };
  }, []);
  return (
    <HStack
      vAlign="center"
      paddingInline={4}
      height="100dvh"
      style={{backgroundColor: 'var(--color-background-surface)', borderInlineStart: '4px solid var(--color-accent)'}}>
      <Text weight="semibold" color="primary" hasTabularNumbers maxLines={1}>
        {text}
      </Text>
    </HStack>
  );
}
