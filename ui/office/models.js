// The Admiral's own models: /models/<name>.glb, from the gitignored ui/models/ folder.
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';

const NAME = /^[a-z0-9-]{1,64}$/;
const cache = new Map(); // name -> Promise<gltf|null>

export function loadCustom(name) {
  if (typeof name !== 'string' || !NAME.test(name)) return Promise.resolve(null);
  if (!cache.has(name)) cache.set(name, load(name));
  return cache.get(name);
}

async function load(name) {
  try {
    const res = await fetch(`/models/${name}.glb`);
    if (!res.ok) return null;
    return await new GLTFLoader().parseAsync(await res.arrayBuffer(), '/models/');
  } catch {
    return null;
  }
}
