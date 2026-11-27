/** The built-in themes. Each has a matching :root[data-skin="id"] block in tokens.css. Earlier themes stay
 * selectable rather than being deleted. */
export interface Skin {
  id: string;
  name: string;
  desc: string;
  /** A dark theme: offered for Dark mode rather than Light. */
  dark: boolean;
  /** CSS background for the preview swatch. */
  swatch: string;
}

export const SKINS: Skin[] = [
  { id: 'bouquet', name: 'White Bouquet', desc: 'Pale paper, fine line flowers, sage green.', swatch: 'linear-gradient(135deg,#ffffff,#dcebe3)', dark: false },
  { id: 'carnation', name: 'Carnation Shadow', desc: 'Lilac grey, like flower shadows on a sunlit wall.', swatch: 'linear-gradient(115deg,#eceaf2 40%,#ffffff 40% 55%,#b9b5d2 55%)', dark: false },
  { id: 'night', name: 'Night Bouquet', desc: 'White Bouquet after dark: charcoal, soft sage and lilac.', swatch: 'linear-gradient(160deg,#22302a,#15171b 60%,#272338)', dark: true },
  { id: 'everscape', name: 'Everscape Dusk', desc: 'A dark theme in sunset coral for late sessions.', swatch: 'linear-gradient(180deg,#27141f,#8f3a38 70%,#ff9466)', dark: true }
];

/** The light and dark theme an app starts with. */
export const DEFAULT_LIGHT = 'bouquet';
export const DEFAULT_DARK = 'night';
