// Minimal hash router: #/home, #/person/<id>, #/person/<id>/edit, #/group/<id>, ...

export type Route =
  | { name: "home" }
  | { name: "graph" }
  | { name: "person"; id: string }
  | { name: "person-edit"; id: string }
  | { name: "person-new" }
  | { name: "group"; id: string }
  | { name: "group-edit"; id: string }
  | { name: "group-new" }
  | { name: "settings" };

function parse(hash: string): Route {
  const [, a, b, c] = hash.replace(/^#/, "").split("/");
  if (a === "person" && b === "new") return { name: "person-new" };
  if (a === "person" && b) return c === "edit" ? { name: "person-edit", id: b } : { name: "person", id: b };
  if (a === "group" && b === "new") return { name: "group-new" };
  if (a === "group" && b) return c === "edit" ? { name: "group-edit", id: b } : { name: "group", id: b };
  if (a === "graph") return { name: "graph" };
  if (a === "settings") return { name: "settings" };
  return { name: "home" };
}

export const router = $state({ route: parse(location.hash) as Route });

window.addEventListener("hashchange", () => {
  router.route = parse(location.hash);
});

export function go(path: string) {
  location.hash = path;
}
