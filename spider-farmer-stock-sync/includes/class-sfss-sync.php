<?php
/**
 * Stock synchronisation engine.
 *
 * @package SpiderFarmerStockSync
 */

defined( 'ABSPATH' ) || exit;

/**
 * Matches the parsed stock list against WooCommerce products by SKU and applies
 * the new stock quantities / statuses.
 */
class SFSS_Sync {

	/**
	 * Run a synchronisation.
	 *
	 * @param bool $dry_run When true, no product is saved; only a preview report is built.
	 * @return array<string,mixed> Result summary.
	 */
	public static function run( $dry_run = false ) {
		$started = microtime( true );

		$result = array(
			'time'       => current_time( 'mysql' ),
			'dry_run'    => (bool) $dry_run,
			'success'    => false,
			'message'    => '',
			'total'      => 0,
			'updated'    => 0,
			'unchanged'  => 0,
			'suspended'  => 0,
			'restocked'  => 0,
			'not_found'  => 0,
			'skipped'    => 0,
			'missing'    => 0,
			'changes'    => array(),
			'not_found_skus' => array(),
			'duration'   => 0,
		);

		if ( ! function_exists( 'wc_get_product' ) || ! function_exists( 'wc_get_product_id_by_sku' ) ) {
			$result['message'] = __( 'WooCommerce ist nicht aktiv – Synchronisierung abgebrochen.', 'spider-farmer-stock-sync' );
			SFSS_Logger::log( $result['message'], 'error' );
			SFSS_Logger::store_result( $result );
			return $result;
		}

		$settings    = SFSS_Settings::all();
		$sku_index   = SFSS_Settings::column_to_index( $settings['sku_column'] );
		$stock_index = SFSS_Settings::column_to_index( $settings['stock_column'] );

		$fetch = SFSS_Fetcher::fetch( $settings['source_url'], $sku_index, $stock_index );

		if ( is_wp_error( $fetch ) ) {
			$result['message'] = $fetch->get_error_message();
			SFSS_Logger::log( 'Fetch-Fehler: ' . $result['message'], 'error' );
			SFSS_Logger::store_result( $result );
			return $result;
		}

		$records = $fetch['records'];
		$result['total'] = count( $records );

		if ( empty( $records ) ) {
			$result['message'] = __( 'Es wurden keine gültigen Bestandszeilen gefunden. Prüfe die Spaltenzuordnung.', 'spider-farmer-stock-sync' );
			SFSS_Logger::log( $result['message'], 'warning' );
			SFSS_Logger::store_result( $result );
			return $result;
		}

		$threshold  = max( 0, (int) $settings['low_stock_threshold'] );
		$max_qty    = max( 0, (int) $settings['max_quantity'] );
		$low_action = $settings['low_stock_action'];
		$manage     = ( 'yes' === $settings['manage_stock'] );

		$matched_ids = array();

		foreach ( $records as $sku => $supplier_qty ) {
			$product_id = wc_get_product_id_by_sku( $sku );

			if ( ! $product_id ) {
				++$result['not_found'];
				if ( count( $result['not_found_skus'] ) < 200 ) {
					$result['not_found_skus'][] = $sku;
				}
				continue;
			}

			$product = wc_get_product( $product_id );
			if ( ! $product ) {
				++$result['skipped'];
				continue;
			}

			$matched_ids[ $product_id ] = true;

			// Determine target quantity + status according to the supplier rule.
			$is_low = ( $supplier_qty < $threshold );

			if ( $is_low && 'outofstock' === $low_action ) {
				$target_qty    = 0;
				$target_status = 'outofstock';
			} else {
				$target_qty = $supplier_qty;
				if ( $max_qty > 0 && $target_qty > $max_qty ) {
					$target_qty = $max_qty;
				}
				$target_status = ( $target_qty > 0 ) ? 'instock' : 'outofstock';
			}

			$old_qty    = $product->get_stock_quantity();
			$old_status = $product->get_stock_status();
			$old_manage = $product->get_manage_stock();

			$needs_update = (
				( null === $old_qty ? -1 : (int) $old_qty ) !== (int) $target_qty
				|| $old_status !== $target_status
				|| ( $manage && ! $old_manage )
			);

			if ( ! $needs_update ) {
				++$result['unchanged'];
				continue;
			}

			$change = array(
				'sku'          => $sku,
				'product_id'   => $product_id,
				'name'         => $product->get_name(),
				'supplier_qty' => $supplier_qty,
				'old_qty'      => $old_qty,
				'new_qty'      => $target_qty,
				'old_status'   => $old_status,
				'new_status'   => $target_status,
				'suspended'    => ( 'outofstock' === $target_status && $is_low ),
			);

			if ( count( $result['changes'] ) < 500 ) {
				$result['changes'][] = $change;
			}

			if ( 'outofstock' === $target_status && 'instock' === $old_status ) {
				++$result['suspended'];
			} elseif ( 'instock' === $target_status && 'outofstock' === $old_status ) {
				++$result['restocked'];
			}

			if ( ! $dry_run ) {
				if ( $manage ) {
					$product->set_manage_stock( true );
					$product->set_stock_quantity( $target_qty );
				}
				$product->set_stock_status( $target_status );
				$product->save();
			}

			++$result['updated'];
		}

		// Optionally handle products that exist in the shop but are missing from the sheet.
		if ( 'outofstock' === $settings['missing_action'] ) {
			$result['missing'] = self::handle_missing( $matched_ids, $dry_run, $result );
		}

		$result['success']  = true;
		$result['duration'] = round( microtime( true ) - $started, 2 );
		$result['message']  = sprintf(
			/* translators: 1: matched rows, 2: updated, 3: not found. */
			__( 'Fertig: %1$d Bestände gelesen, %2$d Produkte aktualisiert, %3$d SKUs ohne Produkt.', 'spider-farmer-stock-sync' ),
			$result['total'],
			$result['updated'],
			$result['not_found']
		);

		SFSS_Logger::log(
			sprintf(
				'%s%s',
				$dry_run ? '[TESTLAUF] ' : '',
				$result['message']
			),
			'info'
		);
		SFSS_Logger::store_result( $result );

		return $result;
	}

	/**
	 * Mark Spider Farmer products that are no longer in the sheet as out of stock.
	 *
	 * Only products carrying an "SF"/"SE"/"SUPP"/"S-" style SKU are considered so
	 * that unrelated shop products are never touched.
	 *
	 * @param array<int,bool> $matched_ids IDs already handled from the sheet.
	 * @param bool            $dry_run     Preview only.
	 * @param array           $result      Result reference for logging changes.
	 * @return int Number of products set out of stock.
	 */
	private static function handle_missing( $matched_ids, $dry_run, &$result ) {
		$count = 0;

		$query = new WP_Query(
			array(
				'post_type'      => array( 'product' ),
				'post_status'    => 'publish',
				'posts_per_page' => 500,
				'fields'         => 'ids',
				'no_found_rows'  => true,
				'meta_query'     => array( // phpcs:ignore WordPress.DB.SlowDBQuery.slow_db_query_meta_query
					array(
						'key'     => '_sku',
						'value'   => '^(SF|SE|SUPP|S-|G[0-9])',
						'compare' => 'REGEXP',
					),
				),
			)
		);

		if ( empty( $query->posts ) ) {
			return 0;
		}

		foreach ( $query->posts as $product_id ) {
			if ( isset( $matched_ids[ $product_id ] ) ) {
				continue;
			}
			$product = wc_get_product( $product_id );
			if ( ! $product ) {
				continue;
			}
			if ( 'outofstock' === $product->get_stock_status() ) {
				continue;
			}

			if ( count( $result['changes'] ) < 500 ) {
				$result['changes'][] = array(
					'sku'          => $product->get_sku(),
					'product_id'   => $product_id,
					'name'         => $product->get_name(),
					'supplier_qty' => null,
					'old_qty'      => $product->get_stock_quantity(),
					'new_qty'      => 0,
					'old_status'   => $product->get_stock_status(),
					'new_status'   => 'outofstock',
					'suspended'    => true,
					'missing'      => true,
				);
			}

			if ( ! $dry_run ) {
				$product->set_stock_status( 'outofstock' );
				if ( 'yes' === SFSS_Settings::get( 'manage_stock' ) ) {
					$product->set_manage_stock( true );
					$product->set_stock_quantity( 0 );
				}
				$product->save();
			}
			++$count;
		}

		return $count;
	}
}
