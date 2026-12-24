// scripts/images.py packs the atlas in this order: the cast, then the crowd.
export const CAST = [
  'meera-jalebi',
  'meera-mehndi',
  'kabir-dhol',
  'kabir-asleep',
  'riya-dawn',
  'riya-shades',
  'trio',
  'dance',
  'hug',
  'toast',
  'waltz',
  'sparkler',
  'couple',
];
export const CROWD = 18;
export const COLS = 8;
export const ROWS = 4;

// `face` is x, y, width and height as shares of the photo, from a real Keepsake 0.4.8 run.
export const GUESTS = {
  meera: {
    name: 'Meera',
    photos: [
      { name: 'meera-jalebi', face: [0.4121, 0.2443, 0.2207, 0.244] },
      { name: 'sparkler', face: [0.2324, 0.2874, 0.1751, 0.1698] },
      { name: 'meera-mehndi', face: [0.4546, 0.2675, 0.2136, 0.215] },
      { name: 'hug', face: [0.2921, 0.3229, 0.1718, 0.1745] },
      { name: 'dance', face: [0.302, 0.3686, 0.1543, 0.1485] },
      { name: 'trio', face: [0.2988, 0.3636, 0.1112, 0.1179] },
    ],
  },
  kabir: {
    name: 'Kabir',
    photos: [
      { name: 'kabir-asleep', face: [0.289, 0.2507, 0.194, 0.1685] },
      { name: 'waltz', face: [0.5612, 0.0792, 0.1079, 0.0987] },
      { name: 'kabir-dhol', face: [0.4076, 0.2268, 0.1341, 0.1546] },
      { name: 'hug', face: [0.4532, 0.2171, 0.164, 0.1532] },
      { name: 'dance', face: [0.5374, 0.3046, 0.153, 0.1573] },
      { name: 'trio', face: [0.4641, 0.2761, 0.1084, 0.1165] },
    ],
  },
  riya: {
    name: 'Riya',
    photos: [
      { name: 'riya-dawn', face: [0.4528, 0.1819, 0.0825, 0.0826] },
      { name: 'toast', face: [0.5261, 0.1399, 0.2165, 0.2236] },
      { name: 'riya-shades', face: [0.4653, 0.2707, 0.1339, 0.1365] },
      { name: 'hug', face: [0.5907, 0.3346, 0.1477, 0.1485] },
      { name: 'waltz', face: [0.7615, 0.2236, 0.1306, 0.0833] },
      { name: 'trio', face: [0.6211, 0.3611, 0.097, 0.1039] },
      { name: 'dance', face: [0.302, 0.3686, 0.1543, 0.1485] },
    ],
  },
};
