/**
 * Rust looks up BackgroundSync methods with JNI GetStaticMethodID.
 * A Kotlin object method is an instance method unless it is @JvmStatic,
 * and the missing static method throws NoSuchMethodError. jni leaves that
 * exception pending, and the process dies when control returns to Java.
 */
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const kt = readFileSync(
  join(dirname(fileURLToPath(import.meta.url)), '../android/src/main/java/app/fuwa/core/BackgroundSync.kt'),
  'utf8'
);
const problems = [];
if (!/^object BackgroundSync \{/m.test(kt)) {
  problems.push('BackgroundSync must stay a Kotlin object');
}

const calledFromRust = ['setEnabled', 'due', 'clearDue'];
const lines = kt.split('\n');
const found = new Set();
for (let i = 0; i < lines.length; i++) {
  const name = lines[i].match(/^  fun (\w+)\(/);
  if (!name) continue;
  found.add(name[1]);
  if (!calledFromRust.includes(name[1])) continue;
  let above = '';
  for (let j = i - 1; j >= 0 && j >= i - 8; j--) {
    const t = lines[j].trim();
    if (t === '' || t.startsWith('@') || t.startsWith('/**') || t.startsWith('*') || t.startsWith('*/')) {
      above += `\n${t}`;
      continue;
    }
    break;
  }
  if (!above.includes('@JvmStatic')) problems.push(`${name[1]} is not @JvmStatic`);
}
for (const name of calledFromRust) {
  if (!found.has(name)) problems.push(`missing fun ${name}`);
}
if (problems.length) {
  console.error(problems.join('\n'));
  process.exit(1);
}
console.log('background-sync: setEnabled, due and clearDue are @JvmStatic');
