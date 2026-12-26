const themes = [
  ["deck", "Колода"], ["print", "Снимок"], ["vinyl", "Винил"], ["garden", "Сад"],
  ["pulse", "Пульс"], ["jelly", "Медуза"], ["cat", "Мурлыка"]
];

const tracks = [
  { title: "Afterglow", artist: "Kira North", art: "art/afterglow.webp", length: 216, color: "#ffab9c" },
  { title: "Deep Blue", artist: "Kai & The Tides", art: "art/pelagic.webp", length: 194, color: "#62efec" },
  { title: "Redline", artist: "Mono District", art: "art/redline.webp", length: 238, color: "#ffa04c" },
  { title: "Wildflowers", artist: "June Valley", art: "art/bloom.webp", length: 201, color: "#fff680" }
];

function trackAt(i) {
  return tracks[i % tracks.length];
}

function picture(i, cls) {
  return `<img class="${cls}" alt="" draggable="false" src="${trackAt(i).art}">`;
}

function stack(i) {
  return picture(i+2, "back far") + picture(i+1, "back near");
}

function widgetMarkup(theme, idx, mode = "clip") {
  return widgetFace(theme, mode, (offset,cls) => picture(idx+offset,cls), trackAt(idx),
    {title:trackAt(idx+1).title,credit:"Заказ от @mira"});
}

// Miniatures retain the distinguishing parts at a scale where a full title is illegible.
function miniature(theme) {
  const sample = {
    deck: stack(0) + picture(0,"front"),
    vinyl: record + picture(2,"sleeve"),
    print: picture(3,"front") + '<i class="tape"></i>' + heart,
    garden: picture(3,"front") + bouquet,
    pulse: wave,
    jelly: jellyfish(true),
    cat: tabby
  };
  return `<div class="thumb" aria-hidden="true"><div class="${theme}"><div class="object">${sample[theme]}</div></div></div>`;
}
