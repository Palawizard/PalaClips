import { createReadStream, statSync } from "node:fs";
import { createServer } from "node:http";
import { basename, join } from "node:path";

const [port, folder] = process.argv.slice(2);

createServer((request, response) => {
  const file = join(folder, basename(request.url));
  const found = statSync(file, { throwIfNoEntry: false });
  if (!found?.isFile()) {
    response.writeHead(404).end();
    return;
  }
  response.writeHead(200, { "Content-Length": found.size });
  createReadStream(file).pipe(response);
}).listen(Number(port), "127.0.0.1");
