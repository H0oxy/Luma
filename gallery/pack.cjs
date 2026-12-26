// Optional: node gallery/pack.cjs [output.html]
const fs = require("node:fs");
const path = require("node:path");

function pack() {
  const read = file => fs.readFileSync(path.join(__dirname, file), "utf8");
  const scripts = [];
  const page = read("index.html")
    .replace(/<link rel="stylesheet" href="((?:\.\.\/web\/designs\/)?[\w-]+\.css)">/g, (_, file) =>
      "<style>\n" + read(file) + "\n</style>")
    .replace(/<script defer src="((?:\.\.\/web\/designs\/)?[\w-]+\.js)"><\/script>/g, (_, file) => {
      scripts.push("<script>\n" + read(file) + "\n</script>");
      return "";
    });
  return page.replace("</body>", () => scripts.join("\n") + "\n</body>")
    .replace(/art\/[\w-]+\.webp/g, file =>
      "data:image/webp;base64," + fs.readFileSync(path.join(__dirname, file)).toString("base64"));
}

if (require.main === module) {
  const file = process.argv[2] || path.join(__dirname, "../dist/Luma - Виджеты.html");
  fs.mkdirSync(path.dirname(file), {recursive:true});
  fs.writeFileSync(file, pack());
  console.log(file);
}

module.exports = pack;
