/** One colour per audio track, in track order, for lanes and meters. */
export const TRACK_COLORS = ['#6aa8ff', '#e58bb8', '#d9b45f', '#a99bff', '#86d39a', '#f0a070', '#7fd6e0', '#d6d07f'];

export const trackColor = (i: number) => TRACK_COLORS[i % TRACK_COLORS.length];
