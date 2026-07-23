<?php
/**
 * Settings storage and defaults.
 *
 * @package SpiderFarmerStockSync
 */

defined( 'ABSPATH' ) || exit;

/**
 * Centralised access to the plugin options.
 *
 * All settings live in a single option array (`sfss_settings`) so that a full
 * configuration snapshot is easy to read, export and reason about.
 */
class SFSS_Settings {

	const OPTION_KEY = 'sfss_settings';

	/**
	 * Default configuration.
	 *
	 * The defaults are pre-configured for the Spider Farmer EU stock sheet:
	 * SKU in column A, EU "Total Inventory" in column E (the "beginnt bei E5"
	 * column), and the supplier's "< 10 units = suspended from sales" rule.
	 *
	 * @return array<string,mixed>
	 */
	public static function defaults() {
		return array(
			// Master switch – the automatic daily sync only runs when enabled.
			'enabled'          => 'no',

			// CSV source. Either a "Publish to web" CSV link or a normal
			// spreadsheet URL (it is auto-converted to a gviz CSV export URL).
			'source_url'       => '',

			// Column that holds the SKU / model name (spreadsheet letter).
			'sku_column'       => 'A',

			// Column that holds the region stock quantity. EU = E.
			'stock_column'     => 'E',

			// Supplier rule: products below this quantity are suspended.
			'low_stock_threshold' => 10,

			// What to do with products below the threshold:
			//  - 'outofstock' : force quantity 0 + status out of stock (default).
			//  - 'real'       : write the real (low) quantity, keep purchasable.
			'low_stock_action' => 'outofstock',

			// Optional upper cap for the synced quantity (0 = no cap). Useful so
			// the shop does not advertise the supplier's full EU pool.
			'max_quantity'     => 0,

			// Turn on "manage stock" on matched products.
			'manage_stock'     => 'yes',

			// Hour of day (site timezone, 0-23) for the daily cron run.
			'cron_hour'        => 4,

			// Keep products that are missing from the sheet untouched (yes) or
			// mark them out of stock (no).
			'missing_action'   => 'ignore', // 'ignore' | 'outofstock'.

			// Number of log entries to keep.
			'log_limit'        => 50,
		);
	}

	/**
	 * Return the full settings array merged with defaults.
	 *
	 * @return array<string,mixed>
	 */
	public static function all() {
		$stored = get_option( self::OPTION_KEY, array() );
		if ( ! is_array( $stored ) ) {
			$stored = array();
		}
		return wp_parse_args( $stored, self::defaults() );
	}

	/**
	 * Get a single setting.
	 *
	 * @param string $key     Setting key.
	 * @param mixed  $default Fallback value.
	 * @return mixed
	 */
	public static function get( $key, $default = null ) {
		$all = self::all();
		if ( array_key_exists( $key, $all ) ) {
			return $all[ $key ];
		}
		return $default;
	}

	/**
	 * Persist the settings array (already sanitised by the caller).
	 *
	 * @param array<string,mixed> $settings Settings to store.
	 * @return void
	 */
	public static function update( array $settings ) {
		update_option( self::OPTION_KEY, $settings );
	}

	/**
	 * Convert a spreadsheet column letter (A, B, .., AA) to a zero-based index.
	 *
	 * Accepts a plain integer index as well, so power users can enter "4".
	 *
	 * @param string|int $letter Column letter or numeric index.
	 * @return int Zero-based column index (>= 0).
	 */
	public static function column_to_index( $letter ) {
		$letter = trim( (string) $letter );

		if ( '' === $letter ) {
			return 0;
		}

		// Allow a raw numeric index.
		if ( ctype_digit( $letter ) ) {
			return max( 0, (int) $letter );
		}

		$letter = strtoupper( preg_replace( '/[^A-Za-z]/', '', $letter ) );
		if ( '' === $letter ) {
			return 0;
		}

		$index = 0;
		$len   = strlen( $letter );
		for ( $i = 0; $i < $len; $i++ ) {
			$index = $index * 26 + ( ord( $letter[ $i ] ) - ord( 'A' ) + 1 );
		}

		return max( 0, $index - 1 );
	}
}
