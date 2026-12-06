// A port nothing is listening on, asked of the system. The checks used to pick a number
// between 47000 and 49900 at random, which is inside the range Linux hands out for outgoing
// connections, so now and then the number was taken and the server couldn't listen.

import net from "node:net";

export function freePort() {
  return new Promise((ok, fail) => {
    const probe = net.createServer();
    probe.once("error", fail);
    probe.listen(0, "127.0.0.1", () => {
      const { port } = probe.address();
      probe.close(() => ok(port));
    });
  });
}
