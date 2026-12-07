/**
 * The world a bench tool makes: `--world <place>` (`crates/client/worldgen` `world.rs`'s places) and `--options
 * town=city,villages=many` (`world_options.rs`; the place's own where not given), passed to the page as they are:
 * the client checks them.
 *
 * `flag(name, fallback)`: the tool's own reader of its command line.
 */

export function worldFlags(flag, fallback = 'country') {
  const world = flag('world', fallback);
  /** The same as the page's URL flags take them (`options=town:city,…`). */
  const query = flag('options', '')
    .split(',')
    .filter(Boolean)
    .map((entry) => entry.replace('=', ':'))
    .join(',');
  return { world, query };
}
