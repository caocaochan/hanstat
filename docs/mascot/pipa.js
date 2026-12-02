// All landmarks are measured on pipa-poses.png, except playEyes and playHand,
// which are on the approved pipa-left.png.
const musician = {
  day: {
    idle: [91, 13, 455, 572], cheer: [697, 13, 455, 572],
    eyes: [[259, 186, 27, 33], [306, 202, 44, 31]],
    lids: [[868, 187, 29, 34], [917, 200, 46, 34]],
    mouth: [276, 235, 29, 19], open: [886, 233, 37, 31],
    accent: [445, 178], raisedHand: [1029, 278],
  },
  night: {
    idle: [85, 639, 459, 591], cheer: [703, 639, 464, 591],
    eyes: [[259, 819, 28, 33], [307, 834, 45, 32]],
    lids: [[884, 816, 29, 35], [933, 832, 46, 35]],
    mouth: [276, 867, 30, 20], open: [903, 861, 38, 34],
    accent: [158, 993], raisedHand: [785, 842],
  },
  playEyes: [[469, 404, 58, 65], [575, 439, 109, 65]],
  playHand: [570, 1002], playAccent: [903, 460],
  pouch: [120, 950, 76, 91], pouchAnchor: [52, 60],
};
