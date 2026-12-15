// GitHub Releases on 127.0.0.1 for the update trial. Serves ROOT/vVERSION/*.
// usage: node mock-releases.cjs ROOT PORT. Every request is printed.
const { createServer } = require("node:http");
const { createReadStream, readdirSync, statSync } = require("node:fs");
const { join } = require("node:path");
const [root, port] = process.argv.slice(2);
const origin = `http://127.0.0.1:${port}`;
const tags = readdirSync(root).filter(name => /^v\d+\.\d+\.\d+$/.test(name)).sort();
const release = tag => JSON.stringify({
  tag_name: tag, draft: false, prerelease: false, body: "Wydanie testowe.",
  assets: readdirSync(join(root, tag)).map(name => ({
    name, size: statSync(join(root, tag, name)).size,
    browser_download_url: `${origin}/files/${tag}/${name}`,
  })),
});
createServer((req, res) => {
  console.log(req.method, req.url);
  const [, kind, ...rest] = req.url.split("/");
  const json = tag => res.writeHead(200, { "content-type": "application/json" }).end(release(tag));
  if (kind === "releases" && rest.join("/") === "latest") return json(tags.at(-1));
  if (kind === "releases" && rest[0] === "tags" && tags.includes(rest[1])) return json(rest[1]);
  if (kind === "files" && tags.includes(rest[0]) && readdirSync(join(root, rest[0])).includes(rest[1])) {
    const path = join(root, rest[0], rest[1]);
    res.writeHead(200, { "content-length": statSync(path).size });
    return createReadStream(path).pipe(res);
  }
  res.writeHead(404).end();
}).listen(Number(port), "127.0.0.1", () => console.log("ready"));
