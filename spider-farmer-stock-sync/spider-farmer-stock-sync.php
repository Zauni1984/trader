<?php
/**
 * Plugin Name:       Spider Farmer Stock Sync
 * Plugin URI:        https://hanfjack.de/
 * Description:        Hält den Warenbestand von Spider-Farmer-Produkten aktuell, indem täglich die EU-Bestandsliste (Google-Sheet) abgerufen und per SKU mit den WooCommerce-Produkten abgeglichen wird.
 * Version:           1.0.0
 * Requires at least: 5.8
 * Requires PHP:      7.4
 * Author:            hanfjack.de
 * License:           GPL-2.0-or-later
 * License URI:       https://www.gnu.org/licenses/gpl-2.0.html
 * Text Domain:       spider-farmer-stock-sync
 * WC requires at least: 6.0
 * WC tested up to:   9.9
 *
 * @package SpiderFarmerStockSync
 */

defined( 'ABSPATH' ) || exit;

define( 'SFSS_VERSION', '1.0.0' );
define( 'SFSS_PLUGIN_FILE', __FILE__ );
define( 'SFSS_PLUGIN_DIR', plugin_dir_path( __FILE__ ) );
define( 'SFSS_PLUGIN_URL', plugin_dir_url( __FILE__ ) );
define( 'SFSS_CRON_HOOK', 'sfss_daily_sync' );

/**
 * PSR-ish autoloader for the plugin classes.
 */
require_once SFSS_PLUGIN_DIR . 'includes/class-sfss-settings.php';
require_once SFSS_PLUGIN_DIR . 'includes/class-sfss-logger.php';
require_once SFSS_PLUGIN_DIR . 'includes/class-sfss-fetcher.php';
require_once SFSS_PLUGIN_DIR . 'includes/class-sfss-sync.php';
require_once SFSS_PLUGIN_DIR . 'includes/class-sfss-admin.php';
require_once SFSS_PLUGIN_DIR . 'includes/class-sfss-plugin.php';

/**
 * Declare compatibility with WooCommerce HPOS (custom order tables).
 */
add_action(
	'before_woocommerce_init',
	function () {
		if ( class_exists( \Automattic\WooCommerce\Utilities\FeaturesUtil::class ) ) {
			\Automattic\WooCommerce\Utilities\FeaturesUtil::declare_compatibility( 'custom_order_tables', SFSS_PLUGIN_FILE, true );
		}
	}
);

/**
 * Boot the plugin once all plugins are loaded (so WooCommerce is available).
 */
add_action( 'plugins_loaded', array( 'SFSS_Plugin', 'instance' ) );

/**
 * Activation: schedule the daily cron event and store default options.
 */
register_activation_hook( __FILE__, array( 'SFSS_Plugin', 'activate' ) );

/**
 * Deactivation: remove the scheduled cron event.
 */
register_deactivation_hook( __FILE__, array( 'SFSS_Plugin', 'deactivate' ) );
